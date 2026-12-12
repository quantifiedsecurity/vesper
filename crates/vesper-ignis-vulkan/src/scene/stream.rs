//! Linux scene uploads through Pulse. The request owns the file, meshlet
//! metadata and destination bytes until Pulse reports its completion.

use super::{Instance, MAX_INSTANCES, MAX_TRIANGLES, PACKED_TRIANGLE_BYTES, Scene};
use crate::{CompressedPage, VulkanError};
use std::fs::File;
use vesper_pulse::driver::{Completion, CompletionDriver, Operation, Request, RequestId};
use vesper_pulse::select::{DriverReport, Preference, open};

// Some drivers truncate the returned Vec to the completed byte count.
// Retain the original length independently to detect premature EOF.
struct Expected {
    bytes: usize,
    load: Load,
}

enum Load {
    Scene {
        instances: Vec<Instance>,
        triangles: u32,
    },
    Page {
        decoded: usize,
    },
}

#[derive(Debug)]
pub struct Page {
    bytes: Vec<u8>,
    decoded: usize,
}
impl Page {
    /// Borrow a fully read raw page for a Device::decompress_pages batch.
    pub fn compressed(&self) -> CompressedPage<'_> {
        CompressedPage {
            bytes: &self.bytes,
            decoded_bytes: self.decoded,
        }
    }
}

#[derive(Debug)]
pub struct LoadedPage {
    pub id: RequestId,
    pub result: Result<Page, VulkanError>,
}

/// Completion of a single range. Only a successful result can be submitted
/// to the renderer. Failed or cancelled requests never change resident data.
#[derive(Debug)]
pub struct LoadedScene {
    pub id: RequestId,
    pub result: Result<Scene, VulkanError>,
}

fn finish(batch: &mut LoadBatch, completion: Completion<Expected>) {
    let Completion {
        id,
        request,
        result,
    } = completion;
    let bytes = match result {
        Err(e) => Err(VulkanError::Io(e.to_string())),
        Ok(n) if n != request.continuation.bytes || n != request.buffer.len() => {
            Err(VulkanError::OutOfBounds("short asset read"))
        }
        Ok(_) => Ok(request.buffer),
    };
    match request.continuation.load {
        Load::Scene {
            instances,
            triangles,
        } => batch.completed.push(LoadedScene {
            id,
            result: bytes.and_then(|data| Scene::read(&instances, triangles, &mut data.as_slice())),
        }),
        Load::Page { decoded } => batch.pages.push(LoadedPage {
            id,
            result: bytes.map(|bytes| Page { bytes, decoded }),
        }),
    }
}

/// Even when a driver error occurs, all harvested completions are returned.
#[derive(Debug)]
pub struct LoadBatch {
    pub completed: Vec<LoadedScene>,
    pub pages: Vec<LoadedPage>,
    pub error: Option<VulkanError>,
}

/// Bounded positional file reads. Auto selection prefers io_uring and falls
/// back to Pulse's epoll driver (inline reads on regular files).
pub struct AssetStream {
    driver: Box<dyn CompletionDriver<Expected>>,
    report: DriverReport,
    capacity: usize,
}

impl AssetStream {
    pub fn new(capacity: u32, preference: Preference) -> Result<Self, VulkanError> {
        if capacity == 0 {
            return Err(VulkanError::InvalidDesc("empty asset stream"));
        }
        let (driver, report) =
            open(capacity, preference).map_err(|e| VulkanError::Io(e.to_string()))?;
        Ok(Self {
            driver: Box::new(driver),
            report,
            capacity: capacity as usize,
        })
    }

    /// Require io_uring registered 2 MiB hugetlb pages. Unlike Auto, this
    /// returns the OS error if the host cannot honor that contract.
    pub fn fixed(capacity: u32) -> Result<Self, VulkanError> {
        use vesper_pulse::{driver::DriverKind, uring::fixed::FixedReads};
        let driver = FixedReads::new(capacity).map_err(|e| VulkanError::Io(e.to_string()))?;
        Ok(Self {
            driver: Box::new(driver),
            capacity: capacity as usize,
            report: DriverReport {
                selected: DriverKind::IoUring,
                preference: Preference::Only(DriverKind::IoUring),
                skipped: vec![],
            },
        })
    }

    pub fn report(&self) -> &DriverReport {
        &self.report
    }

    pub fn pending(&self) -> usize {
        self.driver.pending()
    }

    /// Read the packed little-endian format accepted by [`Scene::read`].
    pub fn request(
        &mut self,
        file: &File,
        offset: u64,
        triangles: u32,
        instances: &[Instance],
    ) -> Result<RequestId, VulkanError> {
        if self.pending() >= self.capacity {
            return Err(VulkanError::Pending);
        }
        if !(1..=MAX_TRIANGLES).contains(&triangles) || instances.len() > MAX_INSTANCES as usize {
            return Err(VulkanError::Limit("scene dimensions"));
        }
        self.start(
            file,
            offset,
            triangles * PACKED_TRIANGLE_BYTES,
            Load::Scene {
                instances: instances.to_vec(),
                triangles,
            },
        )
    }

    /// Read a raw GDeflate page. The caller chooses the GPU batch and order
    /// after polling. Nonblocking polls never wait for GPU work.
    pub fn request_page(
        &mut self,
        file: &File,
        offset: u64,
        bytes: u32,
        decoded: u32,
    ) -> Result<RequestId, VulkanError> {
        if self.pending() >= self.capacity {
            return Err(VulkanError::Pending);
        }
        CompressedPage::validate(bytes as usize, decoded as usize)?;
        self.start(
            file,
            offset,
            bytes,
            Load::Page {
                decoded: decoded as usize,
            },
        )
    }

    fn start(
        &mut self,
        file: &File,
        offset: u64,
        bytes: u32,
        continuation: Load,
    ) -> Result<RequestId, VulkanError> {
        if offset
            .checked_add(u64::from(bytes))
            .is_none_or(|end| end > i64::MAX as u64)
        {
            return Err(VulkanError::OutOfBounds("scene file range"));
        }
        let request = Request {
            file: file
                .try_clone()
                .map_err(|e| VulkanError::Io(e.to_string()))?,
            buffer: vec![0; bytes as usize],
            continuation: Expected {
                bytes: bytes as usize,
                load: continuation,
            },
            operation: Operation::Read,
            offset,
        };
        self.driver
            .submit(request)
            .map_err(|(e, _)| VulkanError::Io(e.to_string()))
    }

    /// Request cancellation. The original completion must still be polled.
    pub fn cancel(&mut self, id: RequestId) -> Result<bool, VulkanError> {
        self.driver
            .cancel(id)
            .map_err(|e| VulkanError::Io(e.to_string()))
    }

    pub fn poll(&mut self, wait: bool) -> LoadBatch {
        let (completed, error) = match self.driver.poll(wait) {
            Ok(done) => (done, None),
            Err(e) => (e.completed, Some(VulkanError::Io(e.error.to_string()))),
        };
        let mut batch = LoadBatch {
            completed: vec![],
            pages: vec![],
            error,
        };
        for item in completed {
            finish(&mut batch, item);
        }
        batch
    }
}

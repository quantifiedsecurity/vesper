use crate::{CasPage, Error};

// Read from the object path supplied by Loom, including non-UTF-8 roots.
// Only the Vesper reader can expose a page after whole-blob validation.
pub(super) fn read_artifact(
    store: &vesper_loom_cas::Store,
    page: CasPage,
    limit: u64,
) -> Result<Box<[u8; crate::PAGE_BYTES]>, Error> {
    use crate::artifact_binding::{ArtifactError, read_artifact_page};
    use std::io::{self, ErrorKind};
    use std::os::unix::ffi::OsStrExt;

    page.validate(limit)?;
    let mut output = Box::new([0; crate::PAGE_BYTES]);
    read_artifact_page(
        store.object_path(&page.object).as_os_str().as_bytes(),
        page.object_len,
        page.offset,
        limit,
        page.object.digest.as_bytes(),
        &mut *output,
    )
    .map_err(|error| match error {
        ArtifactError::UnsafeObject => Error::UnsafeObject,
        ArtifactError::WrongLength => Error::WrongLength,
        ArtifactError::CorruptObject => Error::CorruptObject,
        ArtifactError::InvalidPageRange => Error::InvalidPageRange,
        ArtifactError::InvalidInput => Error::Io(ErrorKind::InvalidInput),
        ArtifactError::UnexpectedEof => Error::Io(ErrorKind::UnexpectedEof),
        ArtifactError::Io(code) => Error::from(io::Error::from_raw_os_error(code as i32)),
    })?;
    Ok(output)
}

#[cfg(test)]
mod artifact_tests {
    use super::*;
    use crate::Limits;
    use crate::artifact_binding::{ArtifactError, read_artifact_page};
    use crate::{PAGE_BYTES, PAGE_SIZE_4K, rust_read_page};
    #[cfg(feature = "vesper-port")]
    use std::hint::black_box;
    use std::{fs, os::unix::ffi::OsStrExt};
    use vesper_loom_cas::{Domain, Store};

    fn fixture(pages: usize) -> (tempfile::TempDir, Store, CasPage) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(temp.path()).unwrap();
        let mut bytes = vec![0; pages * PAGE_BYTES];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (i ^ (i / PAGE_BYTES)) as u8;
        }
        let page = CasPage {
            object: store.put_blob(Domain::Artifact, &bytes).unwrap().id,
            object_len: bytes.len() as u64,
            offset: bytes.len() as u64 - PAGE_SIZE_4K,
        };
        (temp, store, page)
    }

    #[test]
    fn compare_artifact_paths_and_ranges() {
        use std::ffi::OsStr;
        use std::os::unix::fs::{PermissionsExt, symlink};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join(OsStr::from_bytes(b"cas-\xff"));
        let store = Store::open(&root).unwrap();
        let mut cases = 0;
        for count in [1, 2, 3, 5, 17, 31] {
            let mut data = vec![0; count * PAGE_BYTES];
            for (i, chunk) in data.chunks_mut(PAGE_BYTES).enumerate() {
                chunk.fill(i as u8);
            }
            let object = store.put_blob(Domain::Artifact, &data).unwrap().id;
            let path = store.object_path(&object);
            let len = data.len() as u64;
            let mut compare = |object_len, offset, limit| {
                let page = CasPage {
                    object,
                    object_len,
                    offset,
                };
                let expected = rust_read_page(&store, page, limit);
                assert_eq!(read_artifact(&store, page, limit), expected);
                cases += 1;
                expected
            };
            for i in 0..count {
                let offset = i as u64 * PAGE_SIZE_4K;
                let actual = compare(len, offset, len).unwrap();
                assert_eq!(*actual, [i as u8; PAGE_BYTES]);
                assert!(compare(len, offset, len - 1).is_err());
                assert!(compare(len, offset + 1, len).is_err());
            }
            assert!(compare(len, len, len).is_err());
            assert!(compare(len, u64::MAX, len).is_err());
            assert!(compare(len + PAGE_SIZE_4K, 0, u64::MAX).is_err());
            let alias = temp.path().join("alias");
            fs::hard_link(&path, &alias).unwrap();
            assert!(compare(len, 0, len).is_err());
            fs::remove_file(&alias).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(compare(len, 0, len).is_err());
            data[0] ^= 1;
            fs::write(&path, data).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
            assert_eq!(
                compare(len, len - PAGE_SIZE_4K, len),
                Err(Error::CorruptObject)
            );
            fs::rename(&path, &alias).unwrap();
            assert!(compare(len, 0, len).is_err());
            symlink(&alias, &path).unwrap();
            assert!(compare(len, 0, len).is_err());
            fs::remove_file(&path).unwrap();
            fs::remove_file(&alias).unwrap();
            fs::create_dir(&path).unwrap();
            assert!(compare(len, 0, len).is_err());
        }
        assert_eq!(cases, 231);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn verified_reads_match_on_odd_tree_sizes_and_hard_links() {
        for pages in [1, 2, 3, 5, 17, 31] {
            let (temp, store, mut page) = fixture(pages);
            let limit = page.object_len;
            for i in 0..pages {
                page.offset = i as u64 * PAGE_SIZE_4K;
                let expected = rust_read_page(&store, page, limit).unwrap();
                let actual = read_artifact(&store, page, limit).unwrap();
                assert_eq!(expected, actual);
            }
            fs::hard_link(store.object_path(&page.object), temp.path().join("alias")).unwrap();
            assert_eq!(
                rust_read_page(&store, page, limit),
                Err(Error::UnsafeObject)
            );
            assert_eq!(read_artifact(&store, page, limit), Err(Error::UnsafeObject));
        }
    }

    #[test]
    fn changes_outside_the_requested_page_also_fail_verification() {
        use std::ffi::OsStr;

        let (temp, store, page) = fixture(3);
        let file = store.object_path(&page.object);
        let alias = temp.path().join(OsStr::from_bytes(b"non-utf8-\xff"));
        fs::rename(file, &alias).unwrap();
        let path = alias.as_os_str().as_bytes();
        let id = page.object.digest.as_bytes();
        let n = page.object_len;
        let mut output = [0; PAGE_BYTES];
        read_artifact_page(path, n, page.offset, n, id, &mut output).unwrap();
        let mut changed = fs::read(&alias).unwrap();
        assert_eq!(&output, &changed[page.offset as usize..]);
        changed[0] ^= 1;
        let wrong = vesper_loom_cas::blob_id(Domain::Artifact, &changed);
        assert_eq!(
            read_artifact_page(
                path,
                n,
                page.offset,
                n,
                wrong.digest.as_bytes(),
                &mut output
            ),
            Err(ArtifactError::CorruptObject)
        );
        assert_eq!(&output, &changed[page.offset as usize..]);
    }

    #[test]
    fn failures_never_write_to_the_destination() {
        let (_temp, store, page) = fixture(3);
        let file = store.object_path(&page.object);
        let path = file.as_os_str().as_bytes();
        let id = *page.object.digest.as_bytes();
        let n = page.object_len;
        let initial = [0xa5; PAGE_BYTES];
        let mut actual = initial;
        for byte in 0..id.len() {
            let mut wrong = id;
            wrong[byte] ^= 1;
            assert_eq!(
                read_artifact_page(path, n, page.offset, n, &wrong, &mut actual),
                Err(ArtifactError::CorruptObject)
            );
            assert_eq!(actual, initial);
        }
        for (length, offset, limit) in [
            (n, 0, n - 1),
            (Limits::MAX_BLOB_BYTES + PAGE_SIZE_4K, 0, u64::MAX),
            (n, 1, n),
            (n, n, n),
            (n, u64::MAX, n),
            (n - 1, 0, n),
            (0, 0, 0),
        ] {
            assert_eq!(
                read_artifact_page(path, length, offset, limit, &id, &mut actual),
                Err(ArtifactError::InvalidPageRange)
            );
        }
        assert_eq!(
            read_artifact_page(path, n, 0, n, &id, &mut actual[..PAGE_BYTES - 1]),
            Err(ArtifactError::InvalidPageRange)
        );
        assert_eq!(
            read_artifact_page(path, n, 0, n, &id[1..], &mut actual),
            Err(ArtifactError::InvalidPageRange)
        );
        assert_eq!(
            read_artifact_page(b"bad\0path", n, 0, n, &id, &mut actual),
            Err(ArtifactError::InvalidInput)
        );
        assert_eq!(actual, initial);
    }

    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    #[cfg(feature = "vesper-port")]
    fn abba_artifact_page() {
        let (_temp, store, page) = fixture(16);
        let limit = page.object_len;
        let rust = || rust_read_page(black_box(&store), page, limit).unwrap();
        let port = || read_artifact(black_box(&store), page, limit).unwrap();
        assert_eq!(rust(), port());
        crate::port_abba::gate(
            "artifact_page",
            || u64::from(black_box(rust())[0]),
            || u64::from(black_box(port())[0]),
        );
    }
}

//! A pre-recorded, single-queue frame. The slot owns every recorded handle
//! for its entire lifetime. Scene slots discard and rewrite the output on
//! replay. Asset kernels submit once, then detach their retired resources.

use super::*;
use vesper_ignis::lifecycle::MAX_FENCE_VALUE;
use vesper_ignis::{Command, Plan};

#[cfg(target_os = "linux")]
struct Notification {
    fd: crate::SyncFd,
    registered: bool,
}

pub(crate) struct Replay {
    native: Option<crate::vk::native::Pass>,
    backend: VulkanBackend,
    allocator: CommandAllocator,
    resources: FrameResources,
    command: vk::CommandBuffer,
    pending: bool,
    #[cfg(target_os = "linux")]
    copy_uncertain: bool,
    #[cfg(target_os = "linux")]
    notification: Option<Notification>,
}

impl Replay {
    pub(crate) fn new(
        device: &Device,
        plan: &Plan,
        resources: FrameResources,
        native: Option<crate::vk::native::Setup<'_>>,
    ) -> Result<Self, VulkanError> {
        let backend = VulkanBackend::new(device, &[QueueKind::Direct]);
        let backend = match backend {
            Ok(backend) => backend,
            Err(e) => {
                resources.destroy();
                return Err(e);
            }
        };
        let allocator = match device.create_command_allocator(QueueKind::Direct) {
            Ok(a) => a,
            Err(e) => {
                let _ = backend.destroy();
                resources.destroy();
                return Err(e);
            }
        };
        let mut slot = Self {
            native: None,
            backend,
            allocator,
            resources,
            command: vk::CommandBuffer::null(),
            pending: false,
            #[cfg(target_os = "linux")]
            copy_uncertain: false,
            #[cfg(target_os = "linux")]
            notification: None,
        };
        if let Some(setup) = native {
            match setup.record(device, &slot.resources, slot.allocator.pool) {
                Ok(pass) => slot.native = Some(pass),
                Err(e) => {
                    slot.destroy();
                    return Err(e);
                }
            }
        }
        if let Err(e) = slot.record(plan) {
            slot.destroy();
            return Err(e);
        }
        Ok(slot)
    }

    fn record(&mut self, plan: &Plan) -> Result<(), VulkanError> {
        let [stream] = plan.queues.as_slice() else {
            return Err(VulkanError::InvalidDesc("expected one scene queue"));
        };
        let backend = &self.backend;
        let r = &self.resources;
        backend.check_resources(r)?;
        let mut commands = Vec::with_capacity(stream.commands.len());
        for command in &stream.commands {
            commands.push(match command {
                Command::Barriers(b) => QueueCommand::Barriers(b.clone()),
                Command::Execute(p) => QueueCommand::Execute(*p),
                _ => return Err(VulkanError::InvalidDesc("external fence in scene graph")),
            });
        }
        let pairs = split::pair(&commands)?;
        if stream.kind != QueueKind::Direct || !pairs.pairs.is_empty() {
            return Err(VulkanError::InvalidDesc("expected unsplit direct queue"));
        }
        let mut batch = Batch {
            segment: Segment {
                stream: 0,
                waits: vec![],
                signals: vec![],
                body: (0..commands.len()).collect(),
            },
            commands: Vec::with_capacity(commands.len()),
            releases: Dep::default(),
            host_barrier: true,
        };
        let mut layouts = Layouts::new(r);
        let mut stats = SubmitStats::default();
        backend.translate_body(
            Translation {
                secondary: self.native.as_ref().map(|n| (n.pass, n.command)),
                resources: r,
                commands: &commands,
                pairs: &pairs,
                caps: backend.timelines[0].caps,
                kind: stream.kind,
            },
            &batch.segment.body,
            &mut layouts,
            &mut stats,
            &mut batch.commands,
        )?;
        // Exported images are exclusive, single-use and never replayed.
        // Release the final transfer source to the external display engine.
        for (_, texture) in &r.textures {
            if texture.export {
                batch.releases.images.push(ImgDep {
                    image: texture.image,
                    families: (backend.inner.direct.index, vk::QUEUE_FAMILY_FOREIGN_EXT),
                    t: translate::ImageBarrier2 {
                        src_stage: vk::PipelineStageFlags2::ALL_COMMANDS,
                        src_access: vk::AccessFlags2::MEMORY_WRITE,
                        dst_stage: vk::PipelineStageFlags2::NONE,
                        dst_access: vk::AccessFlags2::NONE,
                        old_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        new_layout: vk::ImageLayout::GENERAL,
                        range: vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    },
                });
            }
        }
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.allocator.pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let inner = &backend.inner;
        // SAFETY: the pool is exclusive to this slot and owns the buffer.
        self.command = inner.check("vkAllocateCommandBuffers", unsafe {
            inner.device.allocate_command_buffers(&info)
        })?[0];
        backend.record(
            self.command,
            &batch,
            &[],
            vk::CommandBufferUsageFlags::empty(),
        )?;
        // The texture is private until a successful submission retires.
        layouts.commit(r);
        self.backend.last_stats = stats;
        Ok(())
    }

    pub(crate) fn submit(&mut self) -> Result<(), VulkanError> {
        if self.pending {
            return Err(VulkanError::Pending);
        }
        let inner = &self.backend.inner;
        inner.ensure_live("scene submit")?;
        let t = &mut self.backend.timelines[0];
        if t.submitted >= MAX_FENCE_VALUE {
            return Err(VulkanError::Limit("scene timeline"));
        }
        let next = t.submitted + 1;
        let buffers = [vk::CommandBufferSubmitInfo::default().command_buffer(self.command)];
        let signals = [vk::SemaphoreSubmitInfo::default()
            .semaphore(t.semaphore)
            .value(next)
            .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)];
        let submit = vk::SubmitInfo2::default()
            .command_buffer_infos(&buffers)
            .signal_semaphore_infos(&signals);
        let _guard = inner.submit_lock.lock().unwrap_or_else(|p| p.into_inner());
        // SAFETY: the queue is locked, all referenced resources are owned by
        // the slot and the command buffer's previous execution has retired.
        let result = unsafe {
            inner
                .device
                .queue_submit2(t.queue, &[submit], vk::Fence::null())
        };
        // A lost device cannot prove that no work was published.
        if result.is_ok() || result == Err(vk::Result::ERROR_DEVICE_LOST) {
            t.submitted = next;
            self.pending = true;
        }
        inner.check("vkQueueSubmit2", result)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn watch(
        &mut self,
        waiter: &mut crate::pulse::SyncFdWaiter,
        token: u64,
    ) -> Result<crate::SyncFdKind, VulkanError> {
        if !self.pending || self.notification.as_ref().is_some_and(|n| n.registered) {
            return Err(VulkanError::InvalidDesc(
                "expected an unwatched in-flight scene",
            ));
        }
        // If a full waiter rejects the registration, retain its export for a
        // retry. An outstanding native semaphore must survive until retirement.
        let notification = match self.notification.as_mut() {
            Some(n) => n,
            None => {
                let value = self.backend.timelines[0].submitted;
                let exporter = self.backend.sync_fd_exporter();
                exporter
                    .exports
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .submitted[0] = value;
                let fd = exporter.export(0, value, crate::SyncFdMode::Auto)?;
                self.notification.insert(Notification {
                    fd,
                    registered: false,
                })
            }
        };
        waiter.watch(&notification.fd, token)?;
        notification.registered = true;
        Ok(notification.fd.kind())
    }

    pub(crate) fn wait(&mut self, timeout_ns: u64) -> Result<(), VulkanError> {
        #[cfg(target_os = "linux")]
        if self.copy_uncertain {
            return Err(VulkanError::Pending);
        }
        if !self.pending {
            return Ok(());
        }
        let inner = &self.backend.inner;
        inner.ensure_live("scene wait")?;
        let t = &self.backend.timelines[0];
        let semaphores = [t.semaphore];
        let values = [t.submitted];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        #[cfg(target_os = "linux")]
        let start = self
            .notification
            .as_ref()
            .map(|_| std::time::Instant::now());
        // SAFETY: this slot owns the semaphore, arrays live through the call.
        match unsafe { inner.device.wait_semaphores(&info, timeout_ns) } {
            Err(vk::Result::TIMEOUT) => return Err(VulkanError::Pending),
            result => inner.check("vkWaitSemaphores", result)?,
        }
        #[cfg(target_os = "linux")]
        if let (Some(notification), Some(start)) = (self.notification.take(), start) {
            let left = std::time::Duration::from_nanos(timeout_ns).saturating_sub(start.elapsed());
            match notification.fd.close(left.as_nanos() as u64) {
                Ok(()) => {}
                Err(crate::CloseError::Pending(fd)) => {
                    self.notification = Some(Notification { fd, ..notification });
                    return Err(VulkanError::Pending);
                }
                Err(crate::CloseError::Failed(e)) => return Err(e),
            }
        }
        self.pending = false;
        Ok(())
    }

    pub(crate) fn resources(&self) -> Result<&FrameResources, VulkanError> {
        #[cfg(target_os = "linux")]
        if self.copy_uncertain {
            return Err(VulkanError::Pending);
        }
        if self.pending {
            Err(VulkanError::Pending)
        } else {
            Ok(&self.resources)
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn present(
        &mut self,
        handle: TextureHandle,
        chain: &mut crate::Swapchain,
    ) -> Result<u32, VulkanError> {
        let texture = self
            .resources()?
            .texture(handle)
            .ok_or(VulkanError::UnboundResource(handle.into()))?;
        let result = chain.present_texture(texture);
        if result.is_err() && chain.copy_in_flight() {
            // A failed present can follow a successful blit submission.
            // Prove the direct queue is idle before allowing the next write.
            let inner = &self.backend.inner;
            let _guard = inner.submit_lock.lock().unwrap_or_else(|p| p.into_inner());
            // SAFETY: same device and direct queue zero as the swapchain.
            let idle = unsafe {
                inner
                    .device
                    .queue_wait_idle(self.backend.timelines[0].queue)
            };
            self.copy_uncertain = idle.is_err();
            inner.check("vkQueueWaitIdle", idle)?;
        }
        result
    }

    pub(crate) fn write(&mut self, handle: BufferHandle, data: &[u8]) -> Result<(), VulkanError> {
        self.resources()?;
        let i = buffer_index(&self.resources, handle)
            .ok_or(VulkanError::UnboundResource(handle.into()))?;
        self.resources.buffers[i].1.write(0, data)
    }

    pub(crate) fn write_primitives(
        &mut self,
        ranges: &[std::ops::Range<u32>],
    ) -> Result<(), VulkanError> {
        self.resources()?;
        if let Some(pass) = &mut self.native {
            pass.upload(ranges)?;
        }
        Ok(())
    }

    /// Consume a one-shot command buffer after its GPU work completes.
    /// Detach its resources only after the wait has proved ownership.
    pub(crate) fn finish(mut self, timeout_ns: u64) -> Result<FrameParts, VulkanError> {
        let parts = self
            .wait(timeout_ns)
            .map(|()| std::mem::take(&mut self.resources).into_parts());
        self.destroy();
        parts
    }

    pub(crate) fn destroy(mut self) {
        // Never release referenced objects after a timeout or device loss.
        // The linear Vulkan owners count and quarantine such drops.
        const SHUTDOWN_TIMEOUT_NS: u64 = 10_000_000_000;
        if self.wait(SHUTDOWN_TIMEOUT_NS).is_ok() {
            self.allocator.destroy();
            drop(self.native.take());
            self.resources.destroy();
            let _ = self.backend.destroy();
        } else if let Some(pass) = self.native.take() {
            // The queue may still own the native pass as well as the frame.
            std::mem::forget(pass);
        }
    }
}

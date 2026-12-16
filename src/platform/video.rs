//! Wii video initialization.
//!
//! This adapter sets the VI mode and framebuffer through `ogc-video`, then
//! owns the GX FIFO and the HBC 2D rendering state.

use super::draw_state::{DrawFormat, DrawState};
use crate::png::GxRgba8Texture;

static TRACE_FIRST_PRESENT: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(true);

/// Maximum time to wait for each initial frame retrace without blocking forever.
pub const STARTUP_RETRACE_TIMEOUT_US: u64 = 1_000_000;

#[repr(align(32))]
struct FifoStorage([u8; ogc_gx::GX_FIFO_DEFAULT_SIZE as usize]);

// Reborn observed intermittent real-Wii stalls with a MEM2 command FIFO.
// The Wii DOL linker puts this static in MEM1 .bss. The allocator and XFB
// arena lie beyond the loaded DOL, so neither can reuse these bytes.
static mut GX_FIFO_STORAGE: FifoStorage = FifoStorage([0; ogc_gx::GX_FIFO_DEFAULT_SIZE as usize]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FramebufferInfo {
    pub width: u16,
    pub height: u16,
    pub byte_len: u32,
}

pub struct DisplaySnapshot {
    info: FramebufferInfo,
    bytes: alloc::vec::Vec<u8>,
}

impl DisplaySnapshot {
    pub fn yuyv(&self) -> (u16, u16, usize, &[u8]) {
        let (width, height) = (self.info.width, self.info.height);
        (width, height, usize::from(width).next_multiple_of(16) * 2, &self.bytes)
    }



    /// Build the HOME backdrop without allocating a linear RGBA frame.
    pub fn gx_backdrop(&self) -> Result<GxRgba8Texture, crate::png::PngError> {
        let (width, height, stride, bytes) = self.yuyv();
        GxRgba8Texture::from_yuyv(width, height, stride, bytes)
    }

    pub fn rgba(&self) -> Result<crate::png::RgbaImage, VideoError> {
        let (width, height, stride, bytes) = self.yuyv();
        let (width, height) = (usize::from(width), usize::from(height));
        if width == 0 || height == 0 || !width.is_multiple_of(2) {
            return Err(VideoError::InvalidCaptureDimensions);
        }
        let source = bytes
            .get(..stride * height)
            .ok_or(VideoError::InvalidCaptureDimensions)?;
        let mut pixels = alloc::vec::Vec::new();
        pixels
            // Reserve the per-row PNG filter bytes so screenshot encoding
            // can expand this buffer in place, without a second allocation.
            .try_reserve_exact((width * 4 + 1) * height)
            .map_err(|_| VideoError::CaptureAllocation)?;
        for row in source.chunks_exact(stride) {
            for &pair in row[..width * 2].as_chunks::<4>().0 {
                for pixel in 0..2 {
                    pixels.extend_from_slice(&crate::png::yuyv_pixel(pair, pixel));
                }
            }
        }
        Ok(crate::png::RgbaImage {
            width: width as u32,
            height: height as u32,
            pixels,
        })
    }
}

/// Owns the VI framebuffer and the GX FIFO for the lifetime of the display.
pub struct VideoSystem {
    _fifo: core::ptr::NonNull<ogc_gx::GxFifoObj>,
    draw_state: DrawState,
    native_mii: core::cell::RefCell<Option<super::mii_native::Renderer>>,
    config: ogc_gx::FrameConfig,
    framebuffer: *mut core::ffi::c_void,
    info: FramebufferInfo,
    efb_height: u16,
}

impl VideoSystem {
    pub fn info(&self) -> FramebufferInfo {
        self.info
    }

    /// Keep the memo window fixed while the glyphs move. This clip uses
    /// EFB dimensions, which can differ from the displayed XFB height.
    ///
    /// # Safety
    /// The frame renderer must own an initialized GX FIFO and enter with
    /// the full EFB scissor. No other clip can be active until the guard drops.
    pub(super) unsafe fn clip_text(
        &self,
        clip: crate::render::Rect,
        logical_width: u16,
    ) -> Result<impl Drop + '_, VideoError> {
        struct Restore<'a>(&'a VideoSystem);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                // SAFETY: draw_contents owns GX through the end of this row,
                // including the error paths that return before the next row.
                unsafe {
                    ogc_gx::set_scissor(
                        0,
                        0,
                        u32::from(self.0.info.width),
                        u32::from(self.0.efb_height),
                    );
                }
            }
        }
        let bounds = crate::render::map_rect(
            clip,
            logical_width,
            crate::render::LOGICAL_HEIGHT,
            self.info.width,
            self.efb_height,
        )
        .ok_or(VideoError::InvalidFrameConfig)?;
        let x = libm::roundf(bounds.x) as u32;
        let y = libm::roundf(bounds.y) as u32;
        let width =
            (libm::roundf(bounds.width) as u32).min(u32::from(self.info.width).saturating_sub(x));
        let height =
            (libm::roundf(bounds.height) as u32).min(u32::from(self.efb_height).saturating_sub(y));
        if width == 0 || height == 0 {
            return Err(VideoError::InvalidFrameConfig);
        }
        unsafe { ogc_gx::set_scissor(x, y, width, height) };
        Ok(Restore(self))
    }

    /// Run application startup with CPU-only feedback after scanout is enabled.
    /// The guard never escapes, so the worker relinquishes the XFB before the
    /// caller can publish it or let GX copy to it.
    fn with_startup_feedback<T>(&mut self, initialize: impl FnOnce() -> T) -> T {
        #[cfg(not(feature = "startup-diagnostics"))]
        let feedback = {
            let uncached = ogc_core::mem_k0_to_k1(self.framebuffer as usize);
            // SAFETY: The exclusive video borrow disallows using this XFB
            // inside the startup closure; it has not been published yet.
            unsafe { super::startup_feedback::Feedback::start(self, uncached, self.info) }
        };
        let initialized = initialize();
        #[cfg(not(feature = "startup-diagnostics"))]
        drop(feedback);
        initialized
    }

    /// Publish the framebuffer used by the Reborn screenshot request.
    pub fn publish_for_network_screenshot(&self) {
        super::wiiload::publish_screenshot_framebuffer(
            self.framebuffer as usize,
            self.info.width,
            self.info.height,
            self.info.byte_len,
        );
    }

    /// Copy the displayed YUYV frame after GX has completed presentation.
    pub fn snapshot_display(&self) -> Result<DisplaySnapshot, VideoError> {
        let byte_len = self.info.byte_len as usize;
        let mut bytes = alloc::vec::Vec::new();
        bytes
            .try_reserve_exact(byte_len)
            .map_err(|_| VideoError::CaptureAllocation)?;
        let source = ogc_core::mem_k0_to_k1(self.framebuffer as usize) as *const u8;
        // SAFETY: The XFB is live, GX finished writing it in present, and the
        // uncached alias reads the same bytes the video interface scans out.
        unsafe {
            core::ptr::copy_nonoverlapping(source, bytes.as_mut_ptr(), byte_len);
            bytes.set_len(byte_len);
        }
        Ok(DisplaySnapshot {
            info: self.info,
            bytes,
        })
    }

    /// Restore the original YUYV bytes at retrace, before the browser redraws.
    pub fn restore_display(&self, snapshot: &DisplaySnapshot) -> Result<(), VideoError> {
        if snapshot.info != self.info {
            return Err(VideoError::InvalidCaptureDimensions);
        }
        if !ogc_video::wait_vsync_timeout_us(1_000_000) {
            return Err(VideoError::ViRetraceTimeout);
        }
        let destination = ogc_core::mem_k0_to_k1(self.framebuffer as usize) as *mut u8;
        // SAFETY: This snapshot matches the XFB and presentation completed
        // the last GX write. The video interface only reads the destination.
        unsafe {
            core::ptr::copy_nonoverlapping(
                snapshot.bytes.as_ptr(),
                destination,
                snapshot.bytes.len(),
            );
        }
        ogc_cache::sync();
        self.show();
        Ok(())
    }

    /// Read the completed EFB into a top-to-bottom RGBA8 image.
    pub fn capture_efb_rgba(&self) -> Result<crate::png::RgbaImage, VideoError> {
        let width = self.info.width;
        let height = self.efb_height;
        let byte_len = usize::from(width)
            .checked_mul(usize::from(height))
            .and_then(|pixels| pixels.checked_mul(4))
            .filter(|_| width != 0 && height != 0 && width <= 1024 && height <= 1024)
            .ok_or(VideoError::InvalidCaptureDimensions)?;
        let mut pixels = alloc::vec::Vec::new();
        pixels
            .try_reserve_exact(byte_len)
            .map_err(|_| VideoError::CaptureAllocation)?;
        if !wait_for_gx("capture_gx") {
            return Err(VideoError::GxDrawTimeout);
        }
        for y in 0..height {
            for x in 0..width {
                let mut color = ogc_gx::GxColor::default();
                unsafe { ogc_gx::peek_argb(x, y, &mut color) };
                pixels.extend_from_slice(&[color.r, color.g, color.b, color.a]);
            }
        }
        Ok(crate::png::RgbaImage {
            width: u32::from(width),
            height: u32::from(height),
            pixels,
        })
    }

    #[cfg(feature = "startup-diagnostics")]
    pub fn framebuffer_has_visible_luma(&self) -> bool {
        let framebuffer = ogc_core::mem_k0_to_k1(self.framebuffer as usize) as *const u8;
        (0..self.info.byte_len as usize)
            .step_by(2)
            .any(|offset| unsafe {
                super::diagnostics::has_visible_luma(core::ptr::read_volatile(
                    framebuffer.add(offset),
                ))
            })
    }

    #[cfg(feature = "startup-diagnostics")]
    pub fn framebuffer_has_test_square(&self) -> bool {
        let framebuffer = ogc_core::mem_k0_to_k1(self.framebuffer as usize) as *const u8;
        let stride = (usize::from(self.info.width) + 15) & !15;
        super::diagnostics::test_square_is_white(self.info.width, self.info.height, |x, y| unsafe {
            core::ptr::read_volatile(
                framebuffer.add((usize::from(y) * stride + usize::from(x)) * 2),
            )
        })
    }

    #[cfg(feature = "startup-diagnostics")]
    pub fn efb_has_test_square(&self) -> Result<bool, VideoError> {
        if !unsafe { ogc_gx::finish_frame_and_wait() } {
            return Err(VideoError::GxDrawTimeout);
        }
        let found = super::diagnostics::test_square_is_white_rgb(
            self.info.width,
            self.efb_height,
            |x, y| {
                let mut color = ogc_gx::GxColor::default();
                unsafe { ogc_gx::peek_argb(x, y, &mut color) };
                (color.r, color.g, color.b)
            },
        );
        if !found {
            let mut color = ogc_gx::GxColor::default();
            unsafe { ogc_gx::peek_argb(self.info.width / 2, self.efb_height / 2, &mut color) };
            super::diagnostics::mark(&alloc::format!(
                "EFB RGB {:02X}{:02X}{:02X}",
                color.r,
                color.g,
                color.b,
            ));
            super::diagnostics::hold();
        }
        Ok(found)
    }

    #[cfg(feature = "startup-diagnostics")]
    pub fn paint_scanout_probe(&self, label: &str) {
        let framebuffer = ogc_core::mem_k0_to_k1(self.framebuffer as usize) as *mut u32;
        let words = unsafe {
            core::slice::from_raw_parts_mut(framebuffer, self.info.byte_len as usize / 4)
        };
        super::diagnostics::paint_scanout_probe(
            words,
            usize::from(self.info.width),
            usize::from(self.info.height),
            label,
        );
        unsafe { core::arch::asm!("sync", options(nostack, preserves_flags)) };
    }

    /// Show the renderer framebuffer.
    pub fn show(&self) {
        #[cfg(not(feature = "startup-framebuffer-probe"))]
        unsafe {
            ogc_video::set_next_framebuffer(self.framebuffer)
        };
        ogc_video::set_black(false);
        ogc_video::flush();
    }

    /// Once the first XFB is queued, wait for its next scanout boundary.
    pub fn wait_for_scanout(&self) -> Result<(), VideoError> {
        let started = ogc_lwp::sys::now_ticks();
        if wait_for_retrace() {
            Ok(())
        } else {
            report_wait_failure("post_copy_vi", started);
            Err(VideoError::ViPostCopyRetraceTimeout)
        }
    }

    /// Configure direct-color 2D drawing in pixel coordinates with a y-down axis.
    ///
    /// Call this after GX initialization and again after any code changes GX
    /// vertex, channel, TEV, or blend state.
    pub fn configure_2d(&self) {
        self.draw_state.configure(DrawFormat::Solid, || {
            self.configure_format(DrawFormat::Solid)
        });
    }

    /// Configure textured RGBA8 drawing with the same framebuffer projection.
    pub fn configure_textured_2d(&self) {
        self.draw_state.configure(DrawFormat::Textured, || {
            self.configure_format(DrawFormat::Textured)
        });
    }

    /// Start an HBC frame with the same cache invalidation and default 2D state as C HBC.
    pub fn begin_frame(&self) {
        ogc_gx::inv_vtx_cache();
        unsafe {
            ogc_gx::invalidate_tex_all();
            // HBC draws all 2D quads at one depth in explicit painter order.
            // Coplanar depth tests can reject parts of a later translucent
            // layer where an earlier quad quantized to a closer depth.
            ogc_gx::set_z_mode(ogc_gx::GX_DISABLE, ogc_gx::GX_ALWAYS, ogc_gx::GX_FALSE);
        }
        self.draw_state.configure(DrawFormat::Textured, || {
            self.configure_format(DrawFormat::Textured)
        });
    }

    fn configure_format(&self, format: DrawFormat) {
        let projection = self.projection();
        unsafe {
            match format {
                DrawFormat::Solid => ogc_gx::configure_solid_2d(&projection),
                DrawFormat::Textured => ogc_gx::configure_textured_2d(&projection),
            }
        }
    }

    fn projection(&self) -> ogc_gx::Mtx44 {
        super::projection::projection(self.info.width, self.info.height)
    }

    /// Draw one filled rectangle in framebuffer pixel coordinates.
    ///
    /// # Safety
    /// No other code may change GX state during this call. After an external GX
    /// state change, call `configure_2d` or `configure_textured_2d` to refresh it.
    pub unsafe fn draw_solid_rect(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: ogc_gx::GxColor,
    ) -> Result<(), VideoError> {
        self.draw_state.submit(
            DrawFormat::Solid,
            || self.configure_format(DrawFormat::Solid),
            || {
                unsafe {
                    ogc_gx::draw_solid_rect(x, y, width, height, super::projection::SCENE_Z, color)
                }
                .map_err(VideoError::GxRect)
            },
        )
    }

    /// Draw one quad using the same solid vertex format and projection as fills.
    /// Corners are top-left, top-right, bottom-right, bottom-left.
    ///
    /// # Safety
    /// Keep GX initialized. Do not change GX state during this call.
    pub(crate) unsafe fn draw_gradient_rect(
        &self,
        bounds: crate::render::Rect,
        colors: [crate::render::Color; 4],
    ) -> Result<(), VideoError> {
        if !bounds.is_valid() || !bounds.right().is_finite() || !bounds.bottom().is_finite() {
            return Err(VideoError::GxRect(ogc_gx::GxRectError::InvalidGeometry));
        }
        let vertices = [
            (bounds.x, bounds.y),
            (bounds.right(), bounds.y),
            (bounds.right(), bounds.bottom()),
            (bounds.x, bounds.bottom()),
        ];
        self.draw_state.submit(
            DrawFormat::Solid,
            || self.configure_format(DrawFormat::Solid),
            || {
                unsafe {
                    ogc_gx::begin(ogc_gx::GX_QUADS, ogc_gx::GX_VTXFMT0, 4);
                    for ((x, y), color) in vertices.into_iter().zip(colors) {
                        ogc_gx::position3f32(x, y, super::projection::SCENE_Z);
                        ogc_gx::color4u8(color.red, color.green, color.blue, color.alpha);
                        ogc_gx::tex_coord2f32(0.0, 0.0);
                    }
                    ogc_gx::end();
                }
                Ok(())
            },
        )
    }

    pub(crate) fn install_native_mii(&self, resource: Option<crate::mii_native::Resource>) {
        *self.native_mii.borrow_mut() = resource.map(super::mii_native::Renderer::new);
    }

    pub fn native_mii_available(&self) -> bool {
        self.native_mii.borrow().is_some()
    }

    pub(crate) fn mii_moves(
        &self,
        raw: &crate::mii_native::RawMii,
    ) -> alloc::vec::Vec<crate::mii_native::motion::ClipInfo> {
        self.native_mii
            .borrow()
            .as_ref()
            .map_or_else(alloc::vec::Vec::new, |renderer| renderer.moves(raw))
    }

    pub(crate) fn begin_native_mii_frame(&self, first: Option<crate::mii_native::RawMii>) {
        if let Some(renderer) = self.native_mii.borrow_mut().as_mut() {
            renderer.begin_frame(first);
        }
    }

    pub(crate) unsafe fn draw_native_mii(
        &self,
        request: &crate::mii_native::Draw,
        scale: [f32; 2],
    ) -> bool {
        self.native_mii
            .borrow_mut()
            .as_mut()
            .is_some_and(|renderer| unsafe { renderer.draw(self, request, scale) })
    }

    /// Draw an aligned GX RGBA8 texture in framebuffer pixel coordinates.
    ///
    /// # Safety
    /// The texture must remain alive until GX has completed its queued reads.
    /// No other code may change GX state during this call. After an external GX
    /// state change, call `configure_2d` or `configure_textured_2d` to refresh it.
    pub unsafe fn draw_texture(
        &self,
        texture: &GxRgba8Texture,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Result<(), VideoError> {
        unsafe { self.draw_filtered_texture(texture, x, y, width, height, ogc_gx::GX_NEAR) }
    }

    /// Reborn uses linear sampling for RGBA artwork, not for glyph masks.
    ///
    /// # Safety
    /// The same texture lifetime and GX ownership rules as draw_texture apply.
    pub(crate) unsafe fn draw_artwork(
        &self,
        texture: &GxRgba8Texture,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Result<(), VideoError> {
        unsafe { self.draw_filtered_texture(texture, x, y, width, height, ogc_gx::GX_LINEAR) }
    }

    unsafe fn draw_filtered_texture(
        &self,
        texture: &GxRgba8Texture,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        filter: u8,
    ) -> Result<(), VideoError> {
        self.draw_state.submit(
            DrawFormat::Textured,
            || self.configure_format(DrawFormat::Textured),
            || {
                let mut object = ogc_gx::GxTexObj::default();
                unsafe {
                    ogc_gx::init_tex_obj(
                        &mut object,
                        texture.as_ptr() as *mut core::ffi::c_void,
                        ogc_gx::GxTexObjInit {
                            wd: texture.width,
                            ht: texture.height,
                            fmt: ogc_gx::GX_TF_RGBA8,
                            wrap_s: 0,
                            wrap_t: 0,
                            mipmap: 0,
                        },
                    );
                    ogc_gx::init_tex_obj_filter_mode(&mut object, filter, filter);
                    ogc_gx::draw_textured_rect(
                        &mut object,
                        x,
                        y,
                        width,
                        height,
                        super::projection::SCENE_Z,
                    )
                }
                .map_err(VideoError::GxTexture)
            },
        )
    }

    /// Copy EFB to XFB, wait for GX to finish, and schedule the framebuffer for VI scanout.
    ///
    /// # Safety
    /// The caller must finish drawing the frame and keep all referenced graphics
    /// resources alive until this function returns.
    pub unsafe fn present(&self) -> Result<(), VideoError> {
        let trace = TRACE_FIRST_PRESENT.swap(false, core::sync::atomic::Ordering::Relaxed);
        if trace {
            ogc_system::report(format_args!("HBC: first GX draw wait starting\n"));
        }

        // HBC finishes rendering, waits for the next retrace, and only then copies
        // the EFB to the XFB. This prevents GX from writing the framebuffer while
        // VI scans the same buffer.
        #[cfg(feature = "startup-diagnostics")]
        if trace {
            super::diagnostics::mark("GX DRAW WAIT START");
        }
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::runtime_stage(2048, "PRESENT GX WAIT START");
        if !wait_for_gx("draw_gx") {
            if trace {
                ogc_system::report(format_args!("HBC: first GX draw wait timed out\n"));
            }
            #[cfg(feature = "startup-diagnostics")]
            if trace {
                super::diagnostics::mark("GX DRAW WAIT FAILED");
            }
            return Err(VideoError::GxDrawTimeout);
        }
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::runtime_stage(4096, "PRESENT GX WAIT DONE");
        unsafe {
            ogc_gx::set_z_mode(ogc_gx::GX_ENABLE, ogc_gx::GX_LEQUAL, ogc_gx::GX_TRUE);
            ogc_gx::set_color_update(ogc_gx::GX_TRUE);
        }
        if trace {
            ogc_system::report(format_args!("HBC: first GX draw wait complete\n"));
            ogc_system::report(format_args!("HBC: first VI retrace wait starting\n"));
        }
        #[cfg(feature = "startup-diagnostics")]
        if trace {
            super::diagnostics::mark("GX DRAW WAIT DONE");
            super::diagnostics::mark("VI RETRACE WAIT START");
        }
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::runtime_stage(8192, "PRESENT VI WAIT START");
        let retrace_started = ogc_lwp::sys::now_ticks();
        if !wait_for_retrace() {
            if trace {
                ogc_system::report(format_args!("HBC: first pre-copy VI retrace timed out\n"));
            }
            report_wait_failure("pre_copy_vi", retrace_started);
            return Err(VideoError::ViRetraceTimeout);
        }
        #[cfg(feature = "startup-diagnostics")]
        {
            if trace {
                super::diagnostics::mark("VI POLL RETRACE SEEN");
            }
            super::diagnostics::runtime_stage(16384, "PRESENT VI WAIT DONE");
        }
        if trace {
            ogc_system::report(format_args!("HBC: first VI retrace wait complete\n"));
            ogc_system::report(format_args!("HBC: first XFB copy starting\n"));
        }
        #[cfg(feature = "startup-diagnostics")]
        if trace {
            super::diagnostics::mark("VI RETRACE WAIT DONE");
            super::diagnostics::mark("GX COPY WAIT START");
        }
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::runtime_stage(32768, "PRESENT XFB COPY START");
        unsafe { ogc_gx::copy_display(self.config, true) };
        if trace {
            ogc_system::report(format_args!("HBC: first XFB copy queued\n"));
            ogc_system::report(format_args!("HBC: first XFB copy wait starting\n"));
        }
        if !wait_for_gx("copy_gx") {
            if trace {
                ogc_system::report(format_args!("HBC: first XFB copy wait timed out\n"));
            }
            #[cfg(feature = "startup-diagnostics")]
            if trace {
                super::diagnostics::mark("GX COPY WAIT FAILED");
            }
            return Err(VideoError::GxCopyTimeout);
        }
        if trace {
            ogc_system::report(format_args!("HBC: first XFB copy wait complete\n"));
        }
        #[cfg(feature = "startup-diagnostics")]
        super::diagnostics::runtime_stage(65536, "PRESENT XFB COPY DONE");
        #[cfg(feature = "startup-framebuffer-probe")]
        super::diagnostics::mark("GX XFB COPIED; CPU SCANOUT HELD");
        #[cfg(feature = "startup-diagnostics")]
        if trace {
            super::diagnostics::mark("GX COPY WAIT DONE");
            #[cfg(not(feature = "startup-framebuffer-probe"))]
            super::diagnostics::mark("VI FRAMEBUFFER SET START");
            #[cfg(feature = "startup-framebuffer-probe")]
            super::diagnostics::mark("VI CPU FRAMEBUFFER RETAINED");
        }
        #[cfg(not(feature = "startup-framebuffer-probe"))]
        unsafe {
            ogc_video::set_next_framebuffer(self.framebuffer)
        };
        #[cfg(feature = "startup-diagnostics")]
        if trace {
            #[cfg(not(feature = "startup-framebuffer-probe"))]
            super::diagnostics::mark("VI FRAMEBUFFER SET DONE");
            super::diagnostics::mark("VI FLUSH START");
        }
        ogc_video::flush();
        if trace {
            ogc_system::report(format_args!("HBC: first framebuffer queued for scanout\n"));
        }
        #[cfg(feature = "startup-diagnostics")]
        if trace {
            super::diagnostics::mark("VI FLUSH DONE");
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VideoError {
    NoPreferredMode,
    FramebufferAllocationFailed,
    InvalidFrameConfig,
    InvalidMem1Fifo,
    GxFifoInitializationFailed,
    GxDrawTimeout,
    GxCopyTimeout,
    ViRetraceTimeout,
    ViPostCopyRetraceTimeout,
    ViConfigureRetraceTimeout,
    ViSettleRetraceTimeout,
    InvalidCaptureDimensions,
    CaptureAllocation,
    GxRect(ogc_gx::GxRectError),
    GxTexture(ogc_gx::GxTextureError),
    Font(crate::font::FontError),
    Texture(crate::png::PngError),
    RenderAllocation,
}

/// Initialize VI and select a cleared framebuffer.
///
/// Width and height describe the selected XFB mode. The caller chooses HBC's
/// 640x480 or 852x480 logical viewport and supplies its aspect ratio here.
pub fn initialize(widescreen: bool) -> Result<VideoSystem, VideoError> {
    initialize_gx(prepare_vi(widescreen)?)
}

/// Start HBC's display with PAD, title/ISFS and disc setup between VI and GX.
pub fn initialize_for_hbc(widescreen: bool) -> Result<VideoSystem, VideoError> {
    super::display_startup::initialize(
        || {
            let vi = prepare_vi(widescreen)?;
            video_boot_stage("vi_ready");
            Ok(vi)
        },
        || {
            super::input::initialize_pad();
            video_boot_stage("pad_ready");
        },
        || {
            super::display_startup::prepare_services(
                super::settings::prepare_return_target,
                || {
                    super::usb_startup::check();
                    super::usb_startup::usb_allowed()
                },
                super::settings::prepare_startup_nand,
            );
        },
        || {
            if !super::usb_startup::usb_allowed() {
                return Ok(());
            }
            super::disc::start_stop()?;
            video_boot_stage("disc_submitted");
            Ok(())
        },
        |error: i32| {
            ogc_system::report(format_args!(
                "HBC: startup disc motor stop submission failed: {error}\n"
            ));
            video_boot_stage("disc_rejected");
        },
        |vi| {
            video_boot_stage("gx_start");
            let video = initialize_gx(vi)?;
            video_boot_stage("gx_ready");
            Ok(video)
        },
    )
}

/// Set up the application display, then keep the CPU progress worker scoped
/// to initialization. The caller cannot access or publish the XFB until it returns.
pub fn initialize_hbc_application<T>(
    widescreen: bool,
    initialize: impl FnOnce() -> T,
) -> Result<(VideoSystem, T), VideoError> {
    use super::wiiload::{BootStage, mark_boot_stage};
    let mut video = initialize_for_hbc(widescreen)?;
    mark_boot_stage(BootStage::Video);
    ogc_system::report(format_args!("HBC: video initialized\n"));
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("GX 2D SETUP");
    video.configure_2d();
    mark_boot_stage(BootStage::Gfx);
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("GX 2D READY");
    ogc_system::report(format_args!("HBC: loading settings and theme\n"));
    let startup = video.with_startup_feedback(initialize);
    Ok((video, startup))
}

fn video_boot_stage(stage: &str) {
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=video_boot stage={stage}\n"
    ));
}

struct PreparedVi {
    mode: ogc_video::sys::GxrModeObj,
    framebuffer: *mut core::ffi::c_void,
    byte_len: u32,
}

fn prepare_vi(widescreen: bool) -> Result<PreparedVi, VideoError> {
    // The CPU startup screen already owns VI in diagnostic builds.
    // Reinitializing VI here resets the live retrace and flush state.
    #[cfg(not(feature = "startup-diagnostics"))]
    ogc_video::init();
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("FP AFTER VIDEO INIT ON", "FP AFTER VIDEO INIT OFF");
    #[cfg(not(feature = "startup-diagnostics"))]
    ogc_video::set_black(true);

    let preferred = unsafe { ogc_video::get_preferred_mode(core::ptr::null_mut()) };
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("FP AFTER MODE GET ON", "FP AFTER MODE GET OFF");
    if preferred.is_null() {
        return Err(VideoError::NoPreferredMode);
    }
    let mut mode = unsafe { *preferred };
    (mode.vi_width, mode.vi_x_origin, mode.vi_y_origin) =
        super::video_mode::scanout_geometry(mode.vi_tv_mode, mode.vi_height);
    ogc_system::report(format_args!(
        "HBC: VI mode {} scanout {}x{} at {},{}\n",
        mode.vi_tv_mode, mode.vi_width, mode.vi_height, mode.vi_x_origin, mode.vi_y_origin,
    ));
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("VIDEO ASPECT CHECK");
    configure_vwii_aspect(widescreen);

    unsafe { ogc_video::configure(&mut mode) };
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("FP AFTER VI CONFIG ON", "FP AFTER VI CONFIG OFF");
    ogc_video::flush();
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("VI CONFIG RETRACE WAIT");
    if !ogc_video::wait_vsync_timeout_us(STARTUP_RETRACE_TIMEOUT_US) {
        return Err(VideoError::ViConfigureRetraceTimeout);
    }
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::record_vi("vi_config_retrace");
    #[cfg(feature = "startup-framebuffer-probe")]
    super::diagnostics::event(&alloc::format!(
        "VI CONFIG READBACK mode={} fb={}x{} xfb={} scan={}x{} origin={},{} current={:p} next={:p} retraces={}",
        mode.vi_tv_mode,
        mode.fb_width,
        mode.xfb_height,
        mode.xfb_mode,
        mode.vi_width,
        mode.vi_height,
        mode.vi_x_origin,
        mode.vi_y_origin,
        ogc_video::get_current_framebuffer(),
        ogc_video::get_next_framebuffer(),
        ogc_video::retrace_count(),
    ));
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("FP AFTER RETRACE ON", "FP AFTER RETRACE OFF");

    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("GX FRAMEBUFFER ALLOCATE");
    let framebuffer = unsafe { ogc_system::allocate_framebuffer(&mut mode) };
    if framebuffer.is_null() {
        return Err(VideoError::FramebufferAllocationFailed);
    }
    let byte_len = unsafe { ogc_video::get_frame_buffer_size(&mut mode) };
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::set_gx_framebuffer_info(
        framebuffer as usize,
        mode.fb_width,
        mode.xfb_height,
        byte_len,
    );
    unsafe {
        ogc_cache::dc_invalidate_range(framebuffer.cast_const(), byte_len);
        // COLOR_BLACK from HBC is a zero-valued YUYV framebuffer color.
        // SYS_AllocateFramebuffer returns a cached K0 address. VI and GX use
        // the uncached alias, so clear through K1 to make the pixels visible.
        let framebuffer_k1 = ogc_core::mem_k0_to_k1(framebuffer as usize) as *mut _;
        ogc_video::clear_frame_buffer(&mut mode, framebuffer_k1, 0);
    }
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("FP AFTER XFB CLEAR ON", "FP AFTER XFB CLEAR OFF");

    // Reborn selects the cleared XFB and lets VI settle before it starts GX.
    // Diagnostics keep their CPU framebuffer selected to show startup failures.
    #[cfg(not(feature = "startup-diagnostics"))]
    unsafe {
        ogc_video::set_next_framebuffer(framebuffer);
    }
    ogc_video::flush();
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("VI SETTLE RETRACE WAIT");
    for _ in 0..4 {
        if !ogc_video::wait_vsync_timeout_us(STARTUP_RETRACE_TIMEOUT_US) {
            return Err(VideoError::ViSettleRetraceTimeout);
        }
    }

    Ok(PreparedVi {
        mode,
        framebuffer,
        byte_len,
    })
}

fn initialize_gx(vi: PreparedVi) -> Result<VideoSystem, VideoError> {
    let PreparedVi {
        mode,
        framebuffer,
        byte_len,
    } = vi;
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("GX FIFO START");
    // Reborn aborts the previous GX frame before GX_Init. HBC launches this
    // DOL with the Wii's GX command engine already in use.
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("GX ABORT START");
    ogc_gx::abort_frame();
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark("GX ABORT COMPLETE");
    let storage = &raw mut GX_FIFO_STORAGE;
    // SAFETY: This only computes the field address; no reference to the
    // static is created. GX has exclusive access after its one-time init.
    let base = unsafe { &raw mut (*storage).0 }.cast::<core::ffi::c_void>();
    let size = ogc_gx::GX_FIFO_DEFAULT_SIZE;
    if !super::video_mode::valid_mem1_fifo(base as usize, size as usize) {
        return Err(VideoError::InvalidMem1Fifo);
    }
    // The startup BSS clear can leave dirty cached lines. Flush before
    // enabling the write gather pipe, so later writeback cannot erase commands.
    unsafe { ogc_cache::dc_flush_range(base.cast_const(), size) };
    let fifo = core::ptr::NonNull::new(unsafe { ogc_gx::init(base, size) })
        .ok_or(VideoError::GxFifoInitializationFailed)?;
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=gx_fifo region=mem1 base={base:p} bytes={size} producer={}\n",
        ogc_gx::get_current_gx_thread(),
    ));
    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("FP AFTER GX FIFO ON", "FP AFTER GX FIFO OFF");
    let config =
        ogc_gx::FrameConfig::new(framebuffer, mode.fb_width, mode.efb_height, mode.xfb_height)
            .ok_or(VideoError::InvalidFrameConfig)?
            .with_copy_filter(ogc_gx::GxCopyFilter {
                antialias: mode.aa != 0,
                sample_pattern: mode.sample_pattern,
                vertical_enabled: true,
                vertical_coefficients: mode.vfilter,
            })
            .with_field_mode(
                mode.field_rendering != 0,
                u32::from(mode.vi_height) == u32::from(mode.xfb_height) * 2,
            );
    #[cfg(feature = "startup-diagnostics")]
    let initial_clear = ogc_gx::GxColor {
        r: 192,
        g: 192,
        b: 192,
        a: 255,
    };
    #[cfg(not(feature = "startup-diagnostics"))]
    let initial_clear = ogc_gx::GxColor::default();

    #[cfg(feature = "startup-diagnostics")]
    super::diagnostics::mark_fp_state("GX FP ENABLED", "GX FP DISABLED");
    let display_initialized = unsafe {
        ogc_gx::initialize_display_with_progress(config, initial_clear, |stage| {
            #[cfg(feature = "startup-diagnostics")]
            super::diagnostics::mark(stage);
            if matches!(
                stage,
                "GX SETUP DONE"
                    | "GX SETUP TIMEOUT"
                    | "GX FIRST CLEAR QUEUED"
                    | "GX FIRST CLEAR DONE"
                    | "GX FIRST CLEAR TIMEOUT"
                    | "GX SECOND CLEAR QUEUED"
                    | "GX SECOND CLEAR DONE"
                    | "GX SECOND CLEAR TIMEOUT"
            ) {
                ogc_system::report(format_args!("HBC: {stage}\n"));
            }
        })
    };
    if !display_initialized {
        return Err(VideoError::GxDrawTimeout);
    }

    let video = VideoSystem {
        _fifo: fifo,
        draw_state: DrawState::default(),
        native_mii: core::cell::RefCell::new(None),
        config,
        framebuffer,
        info: FramebufferInfo {
            width: mode.fb_width,
            height: mode.xfb_height,
            byte_len,
        },
        efb_height: mode.efb_height,
    };
    // Reborn enables scanout as soon as both initial GX clears complete.
    // Keep the CPU framebuffer selected in diagnostics until validation passes.
    #[cfg(not(feature = "startup-diagnostics"))]
    {
        video.show();
        ogc_system::report(format_args!(
            "HBC: display enabled after initial GX clears\n"
        ));
    }
    Ok(video)
}

fn configure_vwii_aspect(widescreen: bool) {
    const VWII_MENU_TITLE_ID: u64 = 0x0000_0001_0000_0200;
    let mut content_count = 0;
    let result =
        unsafe { ogc_es_sys::get_title_contents_count(VWII_MENU_TITLE_ID, &mut content_count) };
    if result < 0 || content_count == 0 {
        return;
    }

    unsafe {
        wii_mmio_write32(
            0x0d80_06a0,
            if widescreen { 0x3000_0004 } else { 0x1000_0002 },
        );
        let state = wii_mmio_read32(0x0d80_06a8);
        wii_mmio_write32(0x0d80_06a8, state | 2);
    }
}

/// Read a Wii MMIO register through the uncached hardware alias.
///
/// # Safety
/// `address` must identify a readable Wii register.
unsafe fn wii_mmio_read32(address: u32) -> u32 {
    let register = (0xc000_0000 | address) as *const u32;
    let value = unsafe { core::ptr::read_volatile(register) };
    unsafe { core::arch::asm!("sync", options(nostack, preserves_flags)) };
    value
}

/// Write a Wii MMIO register through the uncached hardware alias.
///
/// # Safety
/// `address` must identify a writable Wii register.
unsafe fn wii_mmio_write32(address: u32, value: u32) {
    let register = (0xc000_0000 | address) as *mut u32;
    unsafe { core::ptr::write_volatile(register, value) };
    unsafe { core::arch::asm!("eieio", options(nostack, preserves_flags)) };
}

/// Wait without depending on an unbounded VI queue sleep. Yield a short
/// interval between polls so storage, networking and IOS worker threads can run.
fn wait_for_retrace() -> bool {
    let ticks = ogc_lwp::sys::TICKS_PER_SECOND;
    super::video_mode::wait_for_counter_advance(
        ogc_video::retrace_count,
        ogc_lwp::sys::now_ticks,
        || ogc_lwp::sys::sleep_ticks(ticks / 1_000),
        ticks * STARTUP_RETRACE_TIMEOUT_US / 1_000_000,
    )
}

/// Direct frame and screenshot callers share one diagnostic boundary. On
/// failure, log while the old VI/CP state is intact, before any GX abort.
fn wait_for_gx(stage: &'static str) -> bool {
    let started = ogc_lwp::sys::now_ticks();
    // SAFETY: All callers own the initialized GX producer.
    let completed = unsafe { ogc_gx::finish_frame_and_wait() };
    if !completed {
        report_wait_failure(stage, started);
    }
    completed
}

fn report_wait_failure(stage: &str, started: u64) {
    let elapsed_ticks = ogc_lwp::sys::now_ticks().wrapping_sub(started);
    let gx = ogc_gx::pipeline_snapshot();
    let vi = ogc_video::read_register_snapshot();
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=video_wait_timeout stage={stage} elapsed_ticks={elapsed_ticks} retraces={} black_requested={} gx={gx:x?} vi={vi:x?}\n",
        ogc_video::retrace_count(),
        ogc_video::snapshot().black,
    ));
}

/// Quiesce the GX command processor before a successor overwrites our MEM1
/// FIFO, then hide the display. A lost VI interrupt must not strand the system
/// at a black screen before reset or application transfer.
pub fn shutdown() {
    if !ogc_gx::abort_frame_with_status() {
        ogc_system::report(format_args!(
            "HBC: GX pixel engine quiet wait expired before abort\n"
        ));
    }
    // SAFETY: No GX producer may resume after shutdown. Null disables CP
    // reads and unlinks the CPU FIFO, even if the last PE command timed out.
    unsafe { ogc_gx::set_gp_fifo(core::ptr::null_mut()) };
    ogc_cache::sync();
    ogc_system::report(format_args!(
        "HBC_UI_EVENT v=1 name=gx_shutdown cp_control={:04x}\n",
        ogc_gx::pipeline_snapshot().cp_control,
    ));
    ogc_video::set_black(true);
    ogc_video::flush();
    for _ in 0..4 {
        let started = ogc_lwp::sys::now_ticks();
        if !wait_for_retrace() {
            report_wait_failure("shutdown_vi", started);
            break;
        }
    }
}

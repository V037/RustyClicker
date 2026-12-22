use crate::core::CoreError;
use crate::matching::rgb_pixel_to_gray;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

pub struct DxgiCapture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging_texture: Option<ID3D11Texture2D>,
    width: u32,
    height: u32,
    origin_x: i32,
    origin_y: i32,
    has_valid_frame: bool,
}

impl DxgiCapture {
    pub(crate) fn new() -> Result<Self, CoreError> {
        unsafe {
            let mut device = None;
            let mut context = None;
            let mut feature_level = D3D_FEATURE_LEVEL_11_0;
            let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];

            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut feature_level),
                Some(&mut context),
            )
            .map_err(|e| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(e.to_string())))
            })?;

            let device = device.ok_or_else(|| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(
                    "D3D11 device creation returned None".to_owned(),
                )))
            })?;
            let context = context.ok_or_else(|| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(
                    "D3D11 context creation returned None".to_owned(),
                )))
            })?;

            let dxgi_device: IDXGIDevice = device.cast().map_err(|e| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(e.to_string())))
            })?;
            let adapter = dxgi_device.GetAdapter().map_err(|e| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(e.to_string())))
            })?;

            // Find an attached desktop display, prioritizing primary monitor (0, 0)
            let mut selected_output = None;
            let mut i = 0;
            while let Ok(output) = adapter.EnumOutputs(i) {
                if let Ok(desc) = output.GetDesc()
                    && desc.AttachedToDesktop.as_bool()
                {
                    let is_primary =
                        desc.DesktopCoordinates.left == 0 && desc.DesktopCoordinates.top == 0;
                    if is_primary {
                        selected_output = Some((output, desc));
                        break;
                    } else if selected_output.is_none() {
                        selected_output = Some((output, desc));
                    }
                }
                i += 1;
            }

            let (output, output_desc) = selected_output.ok_or_else(|| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(
                    "No attached desktop display output found".to_owned(),
                )))
            })?;
            Self::for_output(device, context, output, &output_desc)
        }
    }

    /// One capture per monitor, covering the whole desktop. Fails if any monitor cannot be
    /// captured this way (rotated ones deliver their image unrotated), so the caller can
    /// use GDI for everything instead of missing a screen.
    #[cfg(feature = "app")]
    pub(crate) fn all() -> Result<Vec<Self>, CoreError> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(capture_error)?;
            let mut captures = Vec::new();
            for a in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(a) else {
                    break;
                };
                for o in 0.. {
                    let Ok(output) = adapter.EnumOutputs(o) else {
                        break;
                    };
                    let desc = output.GetDesc().map_err(capture_error)?;
                    if !desc.AttachedToDesktop.as_bool() {
                        continue;
                    }
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                        && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED
                    {
                        return Err(capture_error("rotated monitor"));
                    }
                    let (mut device, mut context) = (None, None);
                    D3D11CreateDevice(
                        &adapter.cast::<IDXGIAdapter>().map_err(capture_error)?,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        HMODULE::default(),
                        D3D11_CREATE_DEVICE_FLAG(0),
                        Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )
                    .map_err(capture_error)?;
                    let (Some(device), Some(context)) = (device, context) else {
                        return Err(capture_error("no graphics device"));
                    };
                    captures.push(Self::for_output(device, context, output, &desc)?);
                }
            }
            if captures.is_empty() {
                return Err(capture_error("no monitor"));
            }
            Ok(captures)
        }
    }

    fn for_output(
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        output: IDXGIOutput,
        output_desc: &DXGI_OUTPUT_DESC,
    ) -> Result<Self, CoreError> {
        unsafe {
            let width = (output_desc.DesktopCoordinates.right - output_desc.DesktopCoordinates.left)
                .max(1) as u32;
            let height = (output_desc.DesktopCoordinates.bottom
                - output_desc.DesktopCoordinates.top)
                .max(1) as u32;
            let origin_x = output_desc.DesktopCoordinates.left;
            let origin_y = output_desc.DesktopCoordinates.top;

            let output1: IDXGIOutput1 = output.cast().map_err(|e| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(e.to_string())))
            })?;
            let duplication = output1.DuplicateOutput(&device).map_err(|e| {
                CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(e.to_string())))
            })?;

            Ok(Self {
                device,
                context,
                duplication,
                staging_texture: None,
                width,
                height,
                origin_x,
                origin_y,
                has_valid_frame: false,
            })
        }
    }

    fn ensure_staging_texture(&mut self) -> Result<ID3D11Texture2D, CoreError> {
        if let Some(texture) = &self.staging_texture {
            return Ok(texture.clone());
        }
        let staging_desc = D3D11_TEXTURE2D_DESC {
            Width: self.width,
            Height: self.height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging = None;
        unsafe {
            self.device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
                .map_err(capture_error)?;
        }
        let staging = staging.ok_or_else(|| capture_error("Staging texture is missing"))?;
        self.staging_texture = Some(staging.clone());
        Ok(staging)
    }

    /// Captures the primary monitor as 8-bit grayscale.
    pub(crate) fn capture(
        &mut self,
        gray: &mut Vec<u8>,
    ) -> Result<(u32, u32, i32, i32), CoreError> {
        self.capture_into(gray, PixelFormat::Gray)
    }

    /// Captures the primary monitor as 32-bit BGRA.
    pub fn capture_bgra(&mut self, bgra: &mut Vec<u8>) -> Result<(u32, u32, i32, i32), CoreError> {
        self.capture_into(bgra, PixelFormat::Bgra)
    }

    /// Pulls the newest desktop frame into the staging texture (if there is one) and
    /// always converts the staging texture into `out`.
    ///
    /// The staging texture keeps the last real frame between calls. Reading it again on
    /// "nothing changed" (timeout) means gray and BGRA captures can be mixed freely: the
    /// caller's buffer is never left empty or stale.
    fn capture_into(
        &mut self,
        out: &mut Vec<u8>,
        format: PixelFormat,
    ) -> Result<(u32, u32, i32, i32), CoreError> {
        let staging = self.refresh()?;
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(capture_error)?;
            let row_pitch = mapped.RowPitch as usize;
            let width = self.width as usize;
            let height = self.height as usize;
            let src_ptr = mapped.pData as *const u8;
            match format {
                PixelFormat::Bgra => {
                    out.resize(width * height * 4, 0);
                    for (y, row_dst) in out.chunks_exact_mut(width * 4).enumerate() {
                        row_dst.copy_from_slice(std::slice::from_raw_parts(
                            src_ptr.add(y * row_pitch),
                            width * 4,
                        ));
                    }
                }
                PixelFormat::Gray => {
                    out.resize(width * height, 0);
                    for (y, row_dst) in out.chunks_exact_mut(width).enumerate() {
                        let row_src =
                            std::slice::from_raw_parts(src_ptr.add(y * row_pitch), width * 4);
                        for (pixel, gray) in row_src.as_chunks::<4>().0.iter().zip(row_dst) {
                            *gray = rgb_pixel_to_gray(pixel[2], pixel[1], pixel[0]);
                        }
                    }
                }
            }
            self.context.Unmap(&staging, 0);
        }
        Ok((self.width, self.height, self.origin_x, self.origin_y))
    }

    /// Position and size of this monitor on the desktop.
    #[cfg(feature = "app")]
    pub(crate) fn bounds(&self) -> (i32, i32, u32, u32) {
        (self.origin_x, self.origin_y, self.width, self.height)
    }

    /// Copies the part of the newest frame that overlaps the desktop rectangle
    /// `(x, y, w, h)` into `out`, a BGRA buffer of exactly that rectangle. Reads only the
    /// pixels it needs, so small areas are cheap.
    #[cfg(feature = "app")]
    pub(crate) fn copy_overlap(
        &mut self,
        out: &mut [u8],
        (x, y, w, h): (i32, i32, u32, u32),
    ) -> Result<(), CoreError> {
        let staging = self.refresh()?;
        let left = x.max(self.origin_x);
        let top = y.max(self.origin_y);
        let right = (x + w as i32).min(self.origin_x + self.width as i32);
        let bottom = (y + h as i32).min(self.origin_y + self.height as i32);
        if right <= left || bottom <= top {
            return Ok(());
        }
        let bytes = (right - left) as usize * 4;
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(capture_error)?;
            for row in top..bottom {
                // SAFETY: the overlap lies inside both the mapped monitor image and, checked
                // by the slice index, the output rectangle.
                let src = std::slice::from_raw_parts(
                    (mapped.pData as *const u8)
                        .add((row - self.origin_y) as usize * mapped.RowPitch as usize)
                        .add((left - self.origin_x) as usize * 4),
                    bytes,
                );
                let at = ((row - y) as usize * w as usize + (left - x) as usize) * 4;
                out[at..at + bytes].copy_from_slice(src);
            }
            self.context.Unmap(&staging, 0);
        }
        Ok(())
    }

    /// Brings the staging texture up to date with the desktop.
    fn refresh(&mut self) -> Result<ID3D11Texture2D, CoreError> {
        let mut staging = self.ensure_staging_texture()?;
        unsafe {
            // A frame with LastPresentTime == 0 only carries a mouse-pointer update; its
            // texture holds no desktop image (it reads as black) and must not be copied.
            // Before the first real frame, keep waiting up to a deadline.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
            loop {
                let timeout = if self.has_valid_frame { 0 } else { 50 };
                let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
                let mut resource = None;
                match self
                    .duplication
                    .AcquireNextFrame(timeout, &mut frame_info, &mut resource)
                {
                    Ok(()) => {
                        let copied = if frame_info.LastPresentTime == 0 {
                            Ok(false)
                        } else {
                            resource
                                .ok_or_else(|| capture_error("empty desktop frame"))
                                .and_then(|r| r.cast::<ID3D11Texture2D>().map_err(capture_error))
                                .and_then(|texture| {
                                    // Size the copy from the real texture: without DPI
                                    // awareness Windows reports a scaled-down monitor
                                    // rectangle, and a mismatched CopyResource silently
                                    // leaves the staging texture black.
                                    let mut desc = D3D11_TEXTURE2D_DESC::default();
                                    texture.GetDesc(&mut desc);
                                    if (desc.Width, desc.Height) != (self.width, self.height) {
                                        self.width = desc.Width;
                                        self.height = desc.Height;
                                        self.staging_texture = None;
                                        staging = self.ensure_staging_texture()?;
                                    }
                                    self.context.CopyResource(&staging, &texture);
                                    Ok(true)
                                })
                        };
                        let _ = self.duplication.ReleaseFrame();
                        if copied? {
                            self.has_valid_frame = true;
                            break;
                        }
                    }
                    Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                        if self.has_valid_frame {
                            break;
                        }
                    }
                    Err(e) => return Err(capture_error(e)),
                }
                if !self.has_valid_frame && std::time::Instant::now() >= deadline {
                    // Nothing drawn since duplication started: let the caller use GDI.
                    return Err(capture_error("DXGI initial frame timeout"));
                }
            }
        }
        Ok(staging)
    }
}

#[derive(Clone, Copy)]
enum PixelFormat {
    Gray,
    Bgra,
}

fn capture_error(error: impl std::fmt::Display) -> CoreError {
    CoreError::ScreenCapture(Box::new(CoreError::CaptureBitmap(error.to_string())))
}

use ffmpeg_next::format::Pixel;

/// Cross-platform Screen Capture source with synthetic fallback.
pub struct ScreenCaptureSource {
    #[cfg(target_os = "windows")]
    surface: Option<windows_capture::Surface>,
    width: usize,
    height: usize,
    synthetic_phase: u32,
}

impl ScreenCaptureSource {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            synthetic_phase: 0,
            #[cfg(target_os = "windows")]
            surface: None,
        }
    }

    /// Read next captured screen frame as RGBA bytes.
    pub fn next_frame(&mut self) -> Vec<u8> {
        self.with_frame(|pixels, format| {
            let mut rgba = pixels.to_vec();
            if format == Pixel::BGRZ {
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                    pixel[3] = 255;
                }
            }
            rgba
        })
    }

    pub(crate) fn with_frame<T>(&mut self, consume: impl FnOnce(&mut [u8], Pixel) -> T) -> T {
        #[cfg(target_os = "windows")]
        {
            if self.surface.is_none() {
                self.surface = windows_capture::Surface::new(self.width, self.height);
            }
            if let Some(pixels) = self.surface.as_mut().and_then(|surface| surface.capture()) {
                return consume(pixels, Pixel::BGRZ);
            }
            self.surface = None;
        }
        consume(&mut self.synthetic_frame(), Pixel::RGBA)
    }

    /// Synthetic simulated desktop screen fallback when native capture is unavailable.
    pub fn synthetic_frame(&mut self) -> Vec<u8> {
        self.synthetic_phase = self.synthetic_phase.wrapping_add(1);
        let mut buf = vec![0u8; self.width * self.height * 4];
        let p = self.synthetic_phase;

        let w = self.width;
        let h = self.height;

        // Background wallpaper: subtle dark gradient with a modern grid pattern
        for y in 0..h {
            let row_offset = y * w * 4;
            let grad_val = 18 + ((y * 22) / h.max(1)) as u8;
            for x in 0..w {
                let px = row_offset + x * 4;
                let is_grid = (x % 40 == 0) || (y % 40 == 0);
                let val = if is_grid { grad_val.saturating_add(6) } else { grad_val };
                buf[px] = val;
                buf[px + 1] = val.saturating_add(3);
                buf[px + 2] = val.saturating_add(8);
                buf[px + 3] = 255;
            }
        }

        // Mock Taskbar at the bottom (40px)
        let taskbar_h = 40.min(h / 8);
        let taskbar_start = h.saturating_sub(taskbar_h);
        for y in taskbar_start..h {
            let row_offset = y * w * 4;
            for x in 0..w {
                let px = row_offset + x * 4;
                buf[px] = 24;
                buf[px + 1] = 26;
                buf[px + 2] = 32;
                buf[px + 3] = 255;
            }
        }

        // Animated pulse cursor / demo activity
        let cursor_x = ((w as f32 * 0.5) + ((p as f32 * 0.05).sin() * (w as f32 * 0.35))) as usize;
        let cursor_y = ((h as f32 * 0.5) + ((p as f32 * 0.04).cos() * (h as f32 * 0.3))) as usize;

        let radius = 10;
        for dy in 0..(radius * 2) {
            let py = cursor_y.saturating_sub(radius) + dy;
            if py >= h {
                continue;
            }
            for dx in 0..(radius * 2) {
                let px = cursor_x.saturating_sub(radius) + dx;
                if px >= w {
                    continue;
                }
                let dist_sq =
                    (dx as isize - radius as isize).pow(2) + (dy as isize - radius as isize).pow(2);
                if dist_sq <= (radius as isize).pow(2) {
                    let idx = (py * w + px) * 4;
                    buf[idx] = 99;
                    buf[idx + 1] = 102;
                    buf[idx + 2] = 241; // primary indigo
                    buf[idx + 3] = 255;
                }
            }
        }

        buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_screen_capture_source_dimensions_and_frame() {
        let mut source = ScreenCaptureSource::new(640, 360);
        let frame = source.next_frame();
        assert_eq!(frame.len(), 640 * 360 * 4);
    }

    #[test]
    fn test_synthetic_screen_frame() {
        let mut source = ScreenCaptureSource::new(320, 240);
        let frame1 = source.synthetic_frame();
        let frame2 = source.synthetic_frame();
        assert_eq!(frame1.len(), 320 * 240 * 4);
        assert_eq!(frame2.len(), 320 * 240 * 4);
        // Animated phase should cause frames to differ
        assert_ne!(frame1, frame2);
    }
}

#[cfg(target_os = "windows")]
mod windows_capture {
    use std::ptr::NonNull;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CURSOR_SHOWING, CURSORINFO, DrawIcon, GetCursorInfo, GetSystemMetrics, SM_CXSCREEN,
        SM_CYSCREEN,
    };

    pub(super) struct Surface {
        dc: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
        pixels: NonNull<u8>,
        width: i32,
        height: i32,
        len: usize,
    }

    impl Surface {
        pub(super) fn new(width: usize, height: usize) -> Option<Self> {
            let len = width.checked_mul(height)?.checked_mul(4)?;
            if len == 0 || len > isize::MAX as usize {
                return None;
            }
            let width = i32::try_from(width).ok()?;
            let height = i32::try_from(height).ok()?;
            unsafe {
                let mut info: BITMAPINFO = std::mem::zeroed();
                info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = width;
                info.bmiHeader.biHeight = -height;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB;
                let dc = CreateCompatibleDC(0);
                if dc == 0 {
                    return None;
                }
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
                if bitmap == 0 || bits.is_null() {
                    DeleteObject(bitmap);
                    DeleteDC(dc);
                    return None;
                }
                let previous = SelectObject(dc, bitmap);
                if previous == 0 || previous == -1 {
                    DeleteObject(bitmap);
                    DeleteDC(dc);
                    return None;
                }
                SetStretchBltMode(dc, HALFTONE);
                Some(Self {
                    dc,
                    bitmap,
                    previous,
                    pixels: NonNull::new_unchecked(bits.cast()),
                    width,
                    height,
                    len,
                })
            }
        }

        pub(super) fn capture(&mut self) -> Option<&mut [u8]> {
            unsafe {
                let w = GetSystemMetrics(SM_CXSCREEN);
                let h = GetSystemMetrics(SM_CYSCREEN);
                if w <= 0 || h <= 0 {
                    return None;
                }
                let screen = GetDC(0);
                if screen == 0 {
                    return None;
                }
                let copied = if (w, h) == (self.width, self.height) {
                    BitBlt(self.dc, 0, 0, w, h, screen, 0, 0, SRCCOPY)
                } else {
                    StretchBlt(self.dc, 0, 0, self.width, self.height, screen, 0, 0, w, h, SRCCOPY)
                };
                let mut cursor: CURSORINFO = std::mem::zeroed();
                cursor.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
                if copied != 0
                    && GetCursorInfo(&mut cursor) != 0
                    && cursor.flags & CURSOR_SHOWING != 0
                    && cursor.hCursor != 0
                {
                    let x = cursor.ptScreenPos.x as i64 * self.width as i64 / w as i64;
                    let y = cursor.ptScreenPos.y as i64 * self.height as i64 / h as i64;
                    DrawIcon(self.dc, x as i32, y as i32, cursor.hCursor);
                }
                let flushed = GdiFlush();
                ReleaseDC(0, screen);
                if copied == 0 || flushed == 0 {
                    return None;
                }
                // The top-down 32-bit DIB has tightly packed rows. GDI has finished
                // drawing and the exclusive borrow prevents reuse while pixels are read.
                Some(std::slice::from_raw_parts_mut(self.pixels.as_ptr(), self.len))
            }
        }
    }

    impl Drop for Surface {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.dc, self.previous);
                DeleteObject(self.bitmap);
                DeleteDC(self.dc);
            }
        }
    }
}

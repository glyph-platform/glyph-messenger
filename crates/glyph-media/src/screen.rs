/// Cross-platform Screen Capture source with synthetic fallback.
pub struct ScreenCaptureSource {
    width: usize,
    height: usize,
    synthetic_phase: u32,
}

impl ScreenCaptureSource {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height, synthetic_phase: 0 }
    }

    /// Read next captured screen frame as RGBA bytes.
    pub fn next_frame(&mut self) -> Vec<u8> {
        #[cfg(target_os = "windows")]
        {
            if let Some(frame) = self.capture_windows_screen() {
                return frame;
            }
        }

        self.synthetic_frame()
    }

    #[cfg(target_os = "windows")]
    fn capture_windows_screen(&mut self) -> Option<Vec<u8>> {
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
            CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, HALFTONE,
            HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CURSOR_SHOWING, CURSORINFO, DrawIcon, GetCursorInfo, GetSystemMetrics, SM_CXSCREEN,
            SM_CYSCREEN,
        };

        unsafe {
            let hdc_screen = GetDC(0 as HWND);
            if hdc_screen == 0 {
                return None;
            }

            let screen_w = GetSystemMetrics(SM_CXSCREEN);
            let screen_h = GetSystemMetrics(SM_CYSCREEN);
            if screen_w <= 0 || screen_h <= 0 {
                ReleaseDC(0 as HWND, hdc_screen);
                return None;
            }

            let hdc_mem = CreateCompatibleDC(hdc_screen);
            if hdc_mem == 0 {
                ReleaseDC(0 as HWND, hdc_screen);
                return None;
            }

            let target_w = self.width as i32;
            let target_h = self.height as i32;

            let hbitmap = CreateCompatibleBitmap(hdc_screen, target_w, target_h);
            if hbitmap == 0 {
                DeleteDC(hdc_mem);
                ReleaseDC(0 as HWND, hdc_screen);
                return None;
            }

            let old_bmp = SelectObject(hdc_mem, hbitmap as HGDIOBJ);

            // Blit screen to memory DC (scaled if target differs from screen)
            if screen_w == target_w && screen_h == target_h {
                BitBlt(hdc_mem, 0, 0, target_w, target_h, hdc_screen, 0, 0, SRCCOPY);
            } else {
                SetStretchBltMode(hdc_mem, HALFTONE);
                StretchBlt(
                    hdc_mem, 0, 0, target_w, target_h, hdc_screen, 0, 0, screen_w, screen_h,
                    SRCCOPY,
                );
            }

            // Draw cursor on the captured surface if visible
            let mut ci: CURSORINFO = std::mem::zeroed();
            ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
            if GetCursorInfo(&mut ci) != 0 && (ci.flags & CURSOR_SHOWING) != 0 && ci.hCursor != 0 {
                let cursor_x = (ci.ptScreenPos.x as i64 * target_w as i64 / screen_w as i64) as i32;
                let cursor_y = (ci.ptScreenPos.y as i64 * target_h as i64 / screen_h as i64) as i32;
                DrawIcon(hdc_mem, cursor_x, cursor_y, ci.hCursor);
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: target_w,
                    biHeight: -target_h, // Negative for top-down DIB
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    biSizeImage: 0,
                    biXPelsPerMeter: 0,
                    biYPelsPerMeter: 0,
                    biClrUsed: 0,
                    biClrImportant: 0,
                },
                bmiColors: [windows_sys::Win32::Graphics::Gdi::RGBQUAD {
                    rgbBlue: 0,
                    rgbGreen: 0,
                    rgbRed: 0,
                    rgbReserved: 0,
                }],
            };

            let mut buf = vec![0u8; self.width * self.height * 4];
            let lines = GetDIBits(
                hdc_mem,
                hbitmap,
                0,
                self.height as u32,
                buf.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            );

            // Clean up GDI objects
            SelectObject(hdc_mem, old_bmp);
            DeleteObject(hbitmap as HGDIOBJ);
            DeleteDC(hdc_mem);
            ReleaseDC(0 as HWND, hdc_screen);

            if lines == 0 {
                return None;
            }

            // Convert BGRA (Windows DIB format) to RGBA
            for pixel in buf.as_chunks_mut::<4>().0 {
                let b = pixel[0];
                let r = pixel[2];
                pixel[0] = r;
                pixel[2] = b;
                pixel[3] = 255;
            }

            Some(buf)
        }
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

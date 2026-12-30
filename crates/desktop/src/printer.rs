//! System printing is only entered from an explicit user action.
//! The dialog, device context and document always live on the same worker thread.
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub dpi: u16,
    pub rgb: Vec<u8>,
}

#[cfg(not(windows))]
pub fn print(_: usize, _: impl FnMut(usize) -> Result<Page, String>) -> Result<usize, String> {
    Err("系统打印仅适用于 Windows".into())
}

#[cfg(windows)]
pub use win::print;
#[cfg(windows)]
mod win {
    use super::Page;
    use std::ptr::null;
    use windows_sys::Win32::{
        Foundation::GlobalFree, Graphics::Gdi::*, Storage::Xps::*, UI::Controls::Dialogs::*,
    };

    struct Device(HDC);
    impl Drop for Device {
        fn drop(&mut self) {
            // SAFETY: only a non-null dialog or CreateDC handle is owned here.
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
    struct Document<'a> {
        device: &'a Device,
        open: bool,
    }
    impl Drop for Document<'_> {
        fn drop(&mut self) {
            // SAFETY: Abort on errors or unwind only after StartDoc succeeded.
            if self.open {
                unsafe {
                    AbortDoc(self.device.0);
                }
            }
        }
    }
    pub fn print(
        pages: usize,
        render: impl FnMut(usize) -> Result<Page, String>,
    ) -> Result<usize, String> {
        let count = u16::try_from(pages)
            .ok()
            .filter(|n| *n > 0)
            .ok_or("页数无效")?;
        let mut dlg = PRINTDLGW {
            lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
            Flags: PD_RETURNDC | PD_NOSELECTION | PD_HIDEPRINTTOFILE,
            nFromPage: 1,
            nToPage: count,
            nMinPage: 1,
            nMaxPage: count,
            nCopies: 1,
            ..Default::default()
        };
        // SAFETY: zero initial handles, no callback, structure lives through the modal call.
        let accepted = unsafe { PrintDlgW(&mut dlg) } != 0;
        // SAFETY: read dialog result immediately on the same thread.
        let error = if accepted {
            0
        } else {
            unsafe { CommDlgExtendedError() }
        };
        for handle in [dlg.hDevMode, dlg.hDevNames] {
            if !handle.is_null() {
                // SAFETY: Windows allocated these two HGLOBALs for this invocation.
                unsafe {
                    GlobalFree(handle);
                }
            }
        }
        let device = (!dlg.hDC.is_null()).then(|| Device(dlg.hDC));
        if !accepted {
            return if error == 0 {
                Ok(0)
            } else {
                Err(format!("打开打印对话框失败（{error}）"))
            };
        }
        let device = device.ok_or("未取得打印机设备")?;
        let (first, last) = if dlg.Flags & PD_PAGENUMS != 0 {
            (dlg.nFromPage, dlg.nToPage)
        } else {
            (1, count)
        };
        if first < 1 || last > count || first > last {
            return Err("打印页码无效".into());
        }
        // Windows Vista+ with PD_RETURNDC and WITHOUT PD_USEDEVMODECOPIESANDCOLLATE:
        // PrintDlg stores selected copies in the returned HDC as well as nCopies.
        // Microsoft explicitly says GDI callers must ignore nCopies and submit each
        // logical page once, otherwise copies are duplicated. Removing the flag also
        // leaves the Copies/Collate controls available if the driver lacks DM_COPIES.
        device.submit(usize::from(first - 1)..usize::from(last), render, None)
    }
    #[derive(Clone, Copy)]
    struct Paper {
        // Printable area, physical paper and origin of printable area on paper;
        // printer reports all three in device units, not the source image DPI.
        printable: [i32; 2],
        physical: [i32; 2],
        offset: [i32; 2],
        dpi: [i32; 2],
    }
    impl Paper {
        fn valid(self) -> bool {
            self.printable.into_iter().chain(self.dpi).all(|v| v > 0)
        }
        fn geometry(self) -> ([i32; 2], [i32; 2]) {
            // Defensive fallback for a driver which reports inconsistent/missing physical caps.
            let valid = (0..2).all(|i| {
                self.physical[i] > 0
                    && self.offset[i] >= 0
                    && self.printable[i].saturating_add(self.offset[i]) <= self.physical[i]
            });
            if valid {
                (self.physical, self.offset)
            } else {
                (self.printable, [0, 0])
            }
        }
        fn landscape(self) -> bool {
            let (phys, _) = self.geometry();
            f64::from(phys[0]) / f64::from(self.dpi[0])
                > f64::from(phys[1]) / f64::from(self.dpi[1])
        }
        fn placement(self, wh: [u32; 2], source_dpi: u16) -> [i32; 4] {
            let (phys, offset) = self.geometry();
            let iw = f64::from(wh[0]) * f64::from(self.dpi[0]) / f64::from(source_dpi);
            let ih = f64::from(wh[1]) * f64::from(self.dpi[1]) / f64::from(source_dpi);
            // Source Page is already a full physical paper raster with user margins.
            // Fit to the actual sheet, NOT the printable rectangle; the printer clips
            // unprintable margins naturally. Align relative to the printer DC origin.
            let scale = (f64::from(phys[0]) / iw)
                .min(f64::from(phys[1]) / ih)
                .min(1.);
            let dw = (iw * scale).round().max(1.) as i32;
            let dh = (ih * scale).round().max(1.) as i32;
            [
                (phys[0] - dw) / 2 - offset[0],
                (phys[1] - dh) / 2 - offset[1],
                dw,
                dh,
            ]
        }
    }
    impl Device {
        fn submit(
            &self,
            pages: std::ops::Range<usize>,
            mut render: impl FnMut(usize) -> Result<Page, String>,
            output: Option<&str>,
        ) -> Result<usize, String> {
            let name: Vec<_> = "NefKon 照片\0".encode_utf16().collect();
            let file = output.map(|s| s.encode_utf16().chain([0]).collect::<Vec<_>>());
            let doc = DOCINFOW {
                cbSize: std::mem::size_of::<DOCINFOW>() as i32,
                lpszDocName: name.as_ptr(),
                lpszOutput: file.as_ref().map_or(null(), |v| v.as_ptr()),
                ..Default::default()
            };
            // SAFETY: both wide strings remain live and NUL terminated for the document.
            if unsafe { StartDocW(self.0, &doc) } <= 0 {
                return Err("打印任务未开始或已取消".into());
            }
            let mut job = Document {
                device: self,
                open: true,
            };
            let count = pages.len();
            for i in pages {
                let page = render(i)?;
                self.draw(page)?;
            }
            // SAFETY: all pages were closed, no other user of this DC.
            if unsafe { EndDoc(self.0) } <= 0 {
                return Err("打印任务提交失败".into());
            }
            job.open = false;
            Ok(count)
        }
        fn draw(&self, page: Page) -> Result<(), String> {
            let Page {
                width: w,
                height: h,
                dpi,
                rgb,
            } = page;
            if w == 0
                || h == 0
                || w > 10000
                || h > 10000
                || dpi == 0
                || rgb.len() != w as usize * h as usize * 3
            {
                return Err("打印图像尺寸无效".into());
            }
            let dc = self.0;
            // SAFETY: this worker owns dc between StartDoc and EndDoc.
            if unsafe { StartPage(dc) } <= 0 {
                return Err("打印机未能开始新页".into());
            }
            let cap = |k: u32| unsafe { GetDeviceCaps(dc, k as i32) };
            let paper = Paper {
                printable: [cap(HORZRES), cap(VERTRES)],
                physical: [cap(PHYSICALWIDTH), cap(PHYSICALHEIGHT)],
                offset: [cap(PHYSICALOFFSETX), cap(PHYSICALOFFSETY)],
                dpi: [cap(LOGPIXELSX), cap(LOGPIXELSY)],
            };
            if !paper.valid() {
                return Err("打印机未提供可用纸张尺寸".into());
            }
            let rotate = paper.landscape() != (w > h);
            let (sw, sh) = if rotate { (h, w) } else { (w, h) };
            let mut bgra = vec![0; sw as usize * sh as usize * 4];
            for (i, src) in rgb.as_chunks::<3>().0.iter().enumerate() {
                let j = if rotate {
                    (i % w as usize) * h as usize + h as usize - 1 - i / w as usize
                } else {
                    i
                };
                bgra[4 * j..4 * j + 4].copy_from_slice(&[src[2], src[1], src[0], 255]);
            }
            let [x, y, dw, dh] = paper.placement([sw, sh], dpi);
            let bitmap = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: sw as i32,
                    biHeight: -(sh as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            // SAFETY: verified, contiguous top-down 32-bit DIB, rows naturally DWORD-aligned.
            let result = unsafe {
                SetStretchBltMode(dc, HALFTONE);
                SetBrushOrgEx(dc, 0, 0, std::ptr::null_mut());
                StretchDIBits(
                    dc,
                    x,
                    y,
                    dw,
                    dh,
                    0,
                    0,
                    sw as i32,
                    sh as i32,
                    bgra.as_ptr().cast(),
                    &bitmap,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };
            if result == 0 || result == GDI_ERROR {
                return Err("打印机无法接收页面图像".into());
            }
            // SAFETY: this page was started successfully above.
            if unsafe { EndPage(dc) } <= 0 {
                return Err("打印机未能完成页面".into());
            }
            Ok(())
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn physical_page_geometry_preserves_margins_and_does_not_shrink_to_printable() {
            let paper = Paper {
                printable: [4600, 6300],
                physical: [5100, 6600],
                offset: [300, 120],
                dpi: [600, 600],
            };
            assert!(paper.valid());
            assert!(!paper.landscape());
            assert_eq!(paper.placement([2550, 3300], 300), [-300, -120, 5100, 6600]);
            assert_eq!(paper.placement([1275, 1650], 300), [975, 1530, 2550, 3300]);
            let bad = Paper {
                physical: [0, 0],
                ..paper
            };
            assert_eq!(bad.geometry(), ([4600, 6300], [0, 0]));
        }
        #[test]
        #[ignore = "Windows Microsoft Print to PDF only, explicit local test destination required"]
        fn virtual_output() {
            let output = std::env::var("NEFKON_TEST_PRINT_PDF").unwrap();
            let path = std::path::Path::new(&output);
            assert!(path.is_absolute() && output.ends_with(".pdf") && !path.exists());
            let printer: Vec<_> = "Microsoft Print to PDF\0".encode_utf16().collect();
            // SAFETY: explicitly named virtual queue only. Never pass a null printer name.
            let handle = unsafe { CreateDCW(null(), printer.as_ptr(), null(), null()) };
            assert!(!handle.is_null());
            let dc = Device(handle);
            let count = dc
                .submit(
                    1..3,
                    |i| {
                        let (width, height) = if i == 1 { (450, 600) } else { (600, 450) };
                        let mut rgb = vec![255; (width * height * 3) as usize];
                        for (n, p) in rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                            let x = n as u32 % width;
                            let y = n as u32 / width;
                            if x > 30 && x < width - 30 && y > 30 && y < height - 30 {
                                p.copy_from_slice(if x < width / 2 {
                                    &[0, 70, 190]
                                } else {
                                    &[220, 60, 10]
                                });
                            }
                        }
                        Ok(Page {
                            width,
                            height,
                            dpi: 75,
                            rgb,
                        })
                    },
                    Some(&output),
                )
                .unwrap();
            assert_eq!(count, 2);
        }
    }
}

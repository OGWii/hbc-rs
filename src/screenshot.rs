//! Shared screenshot filename selection for the production FAT save path.

#[cfg(any(test, target_arch = "powerpc"))]
use alloc::string::String;

#[derive(Debug, Eq, PartialEq)]
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) enum SaveError<E> {
    Storage(E),
    IndexExhausted,
    AllocationFailed,
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn save_png_with<E>(
    bytes: &[u8],
    mut exists: impl FnMut(&str) -> Result<bool, E>,
    mut write: impl FnMut(&str, &[u8]) -> Result<bool, E>,
) -> Result<String, SaveError<E>> {
    save_numbered("hbc-", ".png", 0, |path| {
        if exists(path)? {
            Ok(false)
        } else {
            write(path, bytes)
        }
    })
}

#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) const SHOT_DIRECTORY: &str = "screenshots";
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) fn save_home_shot_with<E>(
    write: impl FnMut(&str) -> Result<bool, E>,
) -> Result<String, SaveError<E>> {
    save_numbered("screenshots/The Homebrew Channel-", ".bmp", 1, write)
}

#[cfg(any(test, target_arch = "powerpc"))]
fn save_numbered<E>(
    stem: &str,
    extension: &str,
    start: usize,
    mut try_create: impl FnMut(&str) -> Result<bool, E>,
) -> Result<String, SaveError<E>> {
    let mut path = String::new();
    path.try_reserve_exact(stem.len() + 3 + extension.len())
        .map_err(|_| SaveError::AllocationFailed)?;
    for index in start..=999 {
        path.clear();
        path.push_str(stem);
        path.push(char::from(b'0' + (index / 100) as u8));
        path.push(char::from(b'0' + ((index / 10) % 10) as u8));
        path.push(char::from(b'0' + (index % 10) as u8));
        path.push_str(extension);
        if try_create(&path).map_err(SaveError::Storage)? {
            return Ok(path);
        }
    }
    Err(SaveError::IndexExhausted)
}

/// BMP keeps only a single output row; the XFB snapshot remains the source.
#[cfg(any(test, target_arch = "powerpc"))]
pub(crate) struct HomeShot<'a> {
    header: [u8; 54],
    source: &'a [u8],
    stride: usize,
    width: usize,
    row: alloc::vec::Vec<u8>,
}

#[cfg(any(test, target_arch = "powerpc"))]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum ShotImageError {
    Dimensions,
    Allocation,
}

#[cfg(any(test, target_arch = "powerpc"))]
impl<'a> HomeShot<'a> {
    pub(crate) fn new(
        width: u16,
        height: u16,
        stride: usize,
        yuyv: &'a [u8],
    ) -> Result<Self, ShotImageError> {
        use ShotImageError::Dimensions;
        let (width, height) = (usize::from(width), usize::from(height));
        if width == 0 || height == 0 || !width.is_multiple_of(2) || stride < width * 2 {
            return Err(Dimensions);
        }
        let bytes = stride.checked_mul(height).ok_or(Dimensions)?;
        let source = yuyv.get(..bytes).ok_or(Dimensions)?;
        let row_len = (width * 3).next_multiple_of(4);
        let image_len = row_len
            .checked_mul(height)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(Dimensions)?;
        let file_len = image_len.checked_add(54).ok_or(Dimensions)?;
        let mut header = [0u8; 54];
        header[..2].copy_from_slice(b"BM");
        header[2..6].copy_from_slice(&file_len.to_le_bytes());
        header[10] = 54;
        header[14] = 40;
        header[18..22].copy_from_slice(&(width as u32).to_le_bytes());
        header[22..26].copy_from_slice(&(height as u32).to_le_bytes());
        header[26] = 1;
        header[28] = 24;
        header[34..38].copy_from_slice(&image_len.to_le_bytes());
        let mut row = alloc::vec::Vec::new();
        row.try_reserve_exact(row_len)
            .map_err(|_| ShotImageError::Allocation)?;
        row.resize(row_len, 0);
        Ok(Self {
            header,
            source,
            stride,
            width,
            row,
        })
    }

    pub(crate) fn write<E>(
        &mut self,
        mut write: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        write(&self.header)?;
        for source_row in self.source.chunks_exact(self.stride).rev() {
            for (pair, output) in source_row[..self.width * 2]
                .as_chunks::<4>()
                .0
                .iter()
                .zip(self.row[..self.width * 3].as_chunks_mut::<6>().0)
            {
                for pixel in 0..2 {
                    let [r, g, b, _] = crate::png::yuyv_pixel(*pair, pixel);
                    output[pixel * 3..pixel * 3 + 3].copy_from_slice(&[b, g, r]);
                }
            }
            write(&self.row)?;
        }
        Ok(())
    }

    /// Coalesce the BMP header and rows before passing them to storage.
    pub(crate) fn write_buffered<E>(
        &mut self,
        buffer: &mut [u8],
        mut write: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        if buffer.is_empty() {
            return self.write(write);
        }
        let mut filled = 0;
        self.write(|mut bytes| {
            while !bytes.is_empty() {
                let count = bytes.len().min(buffer.len() - filled);
                buffer[filled..filled + count].copy_from_slice(&bytes[..count]);
                filled += count;
                bytes = &bytes[count..];
                if filled == buffer.len() {
                    write(buffer)?;
                    filled = 0;
                }
            }
            Ok(())
        })?;
        if filled != 0 {
            write(&buffer[..filled])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{SaveError, save_png_with};
    use alloc::{string::String, vec::Vec};

    #[test]
    fn buffered_shot_preserves_bmp_and_only_submits_full_chunks_before_tail() {
        let yuyv = [42, 128, 61, 128, 100, 128, 150, 128];
        let mut shot = super::HomeShot::new(2, 2, 4, &yuyv).unwrap();
        let mut expected = Vec::new();
        shot.write(|bytes| {
            expected.extend_from_slice(bytes);
            Ok::<_, i32>(())
        })
        .unwrap();
        let mut actual = Vec::new();
        let mut lengths = Vec::new();
        shot.write_buffered(&mut [0; 16], |bytes| {
            lengths.push(bytes.len());
            actual.extend_from_slice(bytes);
            Ok::<_, i32>(())
        })
        .unwrap();
        assert_eq!(actual, expected);
        assert_eq!(lengths, [16, 16, 16, 16, 6]);

        let mut calls = 0;
        let failed = shot.write_buffered(&mut [0; 16], |_| {
            calls += 1;
            Err(-8)
        });
        assert_eq!(failed, Err(-8));
        assert_eq!(calls, 1);
    }

    #[test]
    fn skips_existing_names_and_saves_the_exact_png_bytes() {
        let mut saved: Option<(String, Vec<u8>)> = None;
        let path = save_png_with(
            b"png bytes",
            |path| Ok(path == "hbc-000.png" || path == "hbc-001.png"),
            |path, bytes| {
                saved = Some((path.into(), bytes.to_vec()));
                Ok::<_, ()>(true)
            },
        )
        .unwrap();

        assert_eq!(path, "hbc-002.png");
        assert_eq!(saved, Some(("hbc-002.png".into(), b"png bytes".to_vec())));
    }

    #[test]
    fn reports_existence_check_and_write_failures() {
        assert_eq!(
            save_png_with(b"png", |_| Err(-1), |_, _| Ok::<_, i32>(true)),
            Err(SaveError::Storage(-1))
        );
        assert_eq!(
            save_png_with(b"png", |_| Ok(false), |_, _| Err::<bool, _>(-2)),
            Err(SaveError::Storage(-2))
        );
    }

    #[test]
    fn refuses_to_reuse_any_of_the_thousand_c_screenshot_names() {
        let mut checked = Vec::new();
        let result = save_png_with(
            b"png",
            |path| {
                checked.push(path.to_owned());
                Ok::<_, ()>(true)
            },
            |_, _| Ok(true),
        );

        assert_eq!(result, Err(SaveError::IndexExhausted));
        assert_eq!(checked.len(), 1000);
        assert_eq!(checked.first().map(String::as_str), Some("hbc-000.png"));
        assert_eq!(checked.last().map(String::as_str), Some("hbc-999.png"));
    }

    #[test]
    fn retries_when_exclusive_create_reports_a_name_collision() {
        let mut writes = Vec::new();
        let path = save_png_with(
            b"png",
            |_| Ok::<bool, ()>(false),
            |path, _| {
                writes.push(path.to_owned());
                Ok(path != "hbc-000.png")
            },
        )
        .unwrap();

        assert_eq!(writes, ["hbc-000.png", "hbc-001.png"]);
        assert_eq!(path, "hbc-001.png");
    }
    #[test]
    fn home_shot_bmp_is_bottom_up_bgr_and_pads_rows() {
        // Two active YUYV pixels / four bytes and two bytes XFB padding per row.
        let yuyv = [235, 128, 16, 128, 5, 6, 81, 90, 81, 240, 7, 8];
        let mut shot = super::HomeShot::new(2, 2, 6, &yuyv).unwrap();
        let mut out = Vec::new();
        shot.write(|bytes| {
            out.extend_from_slice(bytes);
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(&out[0..2], b"BM");
        assert_eq!(out.len(), 70);
        assert_eq!(&out[2..6], &70_u32.to_le_bytes());
        assert_eq!(&out[18..26], &[2, 0, 0, 0, 2, 0, 0, 0]);
        assert_eq!(&out[26..30], &[1, 0, 24, 0]);
        assert_eq!(&out[54..62], &[0, 0, 255, 0, 0, 255, 0, 0]);
        assert_eq!(&out[62..], &[255, 255, 255, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn home_shot_rejects_invalid_source_and_stops_on_failed_row() {
        assert!(super::HomeShot::new(3, 1, 8, &[0; 8]).is_err());
        assert!(super::HomeShot::new(2, 2, 4, &[0; 7]).is_err());
        let mut shot = super::HomeShot::new(2, 2, 4, &[0; 8]).unwrap();
        let mut calls = 0;
        assert_eq!(
            shot.write(|_| {
                calls += 1;
                if calls == 2 { Err(17) } else { Ok(()) }
            }),
            Err(17)
        );
        assert_eq!(calls, 2);
    }

    #[test]
    fn home_shot_only_tries_the_999_c_bmp_names_and_never_replaces() {
        let mut names = Vec::new();
        let err = super::save_home_shot_with(|path| {
            names.push(path.to_owned());
            Ok::<_, ()>(false)
        });
        assert_eq!(err, Err(SaveError::IndexExhausted));
        assert_eq!(names.len(), 999);
        assert!(names[0].starts_with(super::SHOT_DIRECTORY));
        assert_eq!(names[0], "screenshots/The Homebrew Channel-001.bmp");
        assert_eq!(names[998], "screenshots/The Homebrew Channel-999.bmp");
        assert_eq!(
            super::save_home_shot_with(|path| Ok::<_, ()>(path.ends_with("002.bmp"))).unwrap(),
            names[1]
        );
    }
}

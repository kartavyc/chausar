pub const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Region {
    // One monitor, no whole-display fallback, including virtual desktops with
    // negative origins. Compare in physical pixels and reject rather than clip.
    pub fn inside(self, monitors: &[Self]) -> bool {
        self.width >= 2
            && self.height >= 2
            && u64::from(self.width) * u64::from(self.height) <= 16_000_000
            && !monitors.contains(&self)
            && monitors.iter().any(|m| {
                self.x >= m.x
                    && self.y >= m.y
                    && self.x.abs_diff(m.x).checked_add(self.width).is_some_and(|x| x <= m.width)
                    && self.y.abs_diff(m.y).checked_add(self.height).is_some_and(|y| y <= m.height)
            })
    }

    #[cfg(any(windows, test))]
    pub fn windows_selection(data: &[u8]) -> Option<(Self, &[u8])> {
        let (header, png) = data.split_at_checked(16)?;
        let area = Self {
            x: i32::from_le_bytes(header[..4].try_into().ok()?),
            y: i32::from_le_bytes(header[4..8].try_into().ok()?),
            width: u32::from_le_bytes(header[8..12].try_into().ok()?),
            height: u32::from_le_bytes(header[12..].try_into().ok()?),
        };
        area.matches(png).then_some((area, png))
    }

    pub fn matches(self, data: &[u8]) -> bool {
        data.len() <= MAX_BYTES
            && data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            && data.get(16..20) == Some(self.width.to_be_bytes().as_slice())
            && data.get(20..24) == Some(self.height.to_be_bytes().as_slice())
            && data.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_proper_selection_within_one_monitor() {
        let display = Region { x: -1920, y: 0, width: 1920, height: 1080 };
        let selection = Region { x: -40, y: 10, width: 40, height: 32 };
        assert!(selection.inside(&[display]));
        for invalid in [
            display,
            Region { x: -39, ..selection },
            Region { width: 0, ..selection },
            Region { height: u32::MAX, ..selection },
            Region { x: i32::MAX, ..selection },
        ] {
            assert!(!invalid.inside(&[display]));
        }
        assert!(!selection.inside(&[]));
        assert!(!selection.inside(&[display, selection]));
    }

    #[test]
    fn windows_pipe_requires_the_selected_dimensions_and_supports_negative_origins() {
        let png = include_bytes!("../../../icons/32x32.png");
        let header = [-42_i32, 5, 32, 32].map(i32::to_le_bytes).concat();
        let mut data = [header.as_slice(), png.as_slice()].concat();
        let (area, image) = Region::windows_selection(&data).unwrap();
        assert_eq!(area, Region { x: -42, y: 5, width: 32, height: 32 });
        assert_eq!(image, png);
        assert!(Region::windows_selection(png).is_none());
        assert!(Region::windows_selection(&header[..15]).is_none());
        data[8] = 31;
        assert!(Region::windows_selection(&data).is_none());
    }

    #[test]
    fn wrong_size_truncated_or_extra_pixels_never_reach_preview() {
        let png = include_bytes!("../../../icons/32x32.png");
        let selection = Region { x: 0, y: 0, width: 32, height: 32 };
        assert!(selection.matches(png));
        assert!(!selection.matches(&png[..24]));
        assert!(!Region { width: 31, ..selection }.matches(png));
        assert!(!Region { height: 33, ..selection }.matches(png));
        assert!(!selection.matches(&[png.as_slice(), b"extra"].concat()));
    }
}

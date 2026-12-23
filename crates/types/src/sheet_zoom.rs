const MIN: u16 = 10;
const MAX: u16 = 400;

// A sheet's zoom in whole percent, within the range Excel reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SheetZoom(u16);

impl Default for SheetZoom {
    fn default() -> SheetZoom {
        SheetZoom(100)
    }
}

impl SheetZoom {
    pub fn new(percent: u16) -> Option<SheetZoom> {
        (MIN..=MAX).contains(&percent).then_some(SheetZoom(percent))
    }

    pub fn from_factor(factor: f32) -> SheetZoom {
        SheetZoom(((factor * 100.0).round() as u16).clamp(MIN, MAX))
    }

    pub fn percent(self) -> u16 {
        self.0
    }

    pub fn factor(self) -> f32 {
        f32::from(self.0) / 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::SheetZoom;

    #[test]
    fn only_what_excel_allows_is_a_zoom() {
        assert_eq!(SheetZoom::new(9), None);
        assert_eq!(SheetZoom::new(10).map(SheetZoom::percent), Some(10));
        assert_eq!(SheetZoom::new(400).map(SheetZoom::percent), Some(400));
        assert_eq!(SheetZoom::new(401), None);
    }

    #[test]
    fn every_zoom_survives_the_way_through_its_factor() {
        for percent in 10..=400 {
            let zoom = SheetZoom::new(percent).unwrap();
            assert_eq!(SheetZoom::from_factor(zoom.factor()), zoom);
        }
    }

    #[test]
    fn a_factor_out_of_range_takes_the_nearest_end() {
        assert_eq!(SheetZoom::from_factor(-1.0).percent(), 10);
        assert_eq!(SheetZoom::from_factor(f32::NAN).percent(), 10);
        assert_eq!(SheetZoom::from_factor(1e9).percent(), 400);
    }
}

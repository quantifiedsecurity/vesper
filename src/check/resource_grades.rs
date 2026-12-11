use super::Checker;

impl Checker<'_> {
    pub(super) fn check_resource_grades(&mut self) {
        self.error(
            "E1594",
            "resource effect grades are not supported yet",
            0..0,
        );
    }
}

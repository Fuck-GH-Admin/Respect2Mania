/// The work currently being performed by a skin or comparison chart export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportStage {
    Catalogue,
    Notes,
    Gear,
    Decorations,
    Layout,
    Effects,
    Sounds,
    Archive,
    Practice,
}

impl ExportStage {
    pub fn english_label(self) -> &'static str {
        match self {
            Self::Catalogue => "Reading the skin library",
            Self::Notes => "Preparing notes",
            Self::Gear => "Reading Gear and decoration assets",
            Self::Decorations => "Rendering DJMAX decorations",
            Self::Layout => "Building the mania stage",
            Self::Effects => "Preparing judgement, hit effects, and combo",
            Self::Sounds => "Preparing sounds",
            Self::Archive => "Writing the .osk",
            Self::Practice => "Writing the comparison chart",
        }
    }
}

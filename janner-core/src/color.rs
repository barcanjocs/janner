//! A project's colour: a dot beside it wherever it shows, picked from a
//! few that read on light and dark, in a window and a terminal alike.
//! `c:pink` on a project's line sets it (`c:none` clears it); the desktop
//! app's sidebar menu picks it too. None set, the dot is faint.

/// The colours a project can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectColor {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Indigo,
    Purple,
    Pink,
    Grey,
}

impl ProjectColor {
    /// Every one, in the order they're offered.
    pub const ALL: [ProjectColor; 10] = [
        ProjectColor::Red,
        ProjectColor::Orange,
        ProjectColor::Yellow,
        ProjectColor::Green,
        ProjectColor::Teal,
        ProjectColor::Blue,
        ProjectColor::Indigo,
        ProjectColor::Purple,
        ProjectColor::Pink,
        ProjectColor::Grey,
    ];

    /// As kept and typed: `pink`.
    pub fn as_str(self) -> &'static str {
        match self {
            ProjectColor::Red => "red",
            ProjectColor::Orange => "orange",
            ProjectColor::Yellow => "yellow",
            ProjectColor::Green => "green",
            ProjectColor::Teal => "teal",
            ProjectColor::Blue => "blue",
            ProjectColor::Indigo => "indigo",
            ProjectColor::Purple => "purple",
            ProjectColor::Pink => "pink",
            ProjectColor::Grey => "grey",
        }
    }

    /// By name, any case; `gray` too.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        let text = if text == "gray" {
            "grey".to_string()
        } else {
            text
        };
        Self::ALL.into_iter().find(|c| c.as_str() == text)
    }

    /// As said: `Pink`.
    pub fn name(self) -> String {
        let name = self.as_str();
        name[..1].to_uppercase() + &name[1..]
    }

    /// Its RGB, for a window: mid tones that read on light and dark.
    pub fn rgb(self) -> u32 {
        match self {
            ProjectColor::Red => 0xe5484d,
            ProjectColor::Orange => 0xf2833a,
            ProjectColor::Yellow => 0xe7b416,
            ProjectColor::Green => 0x46a758,
            ProjectColor::Teal => 0x12a594,
            ProjectColor::Blue => 0x3e7bfa,
            ProjectColor::Indigo => 0x5b5bd6,
            ProjectColor::Purple => 0x8e4ec6,
            ProjectColor::Pink => 0xe54d9e,
            ProjectColor::Grey => 0x8b8d98,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_read_back_by_name() {
        for color in ProjectColor::ALL {
            assert_eq!(ProjectColor::parse(color.as_str()), Some(color));
        }
        assert_eq!(ProjectColor::parse("Gray"), Some(ProjectColor::Grey));
        assert_eq!(ProjectColor::parse("mauve"), None);
        assert_eq!(ProjectColor::Pink.name(), "Pink");
    }
}

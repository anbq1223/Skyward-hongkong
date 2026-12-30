//! What is wrong with the second system, said plainly enough to read in the
//! log and short enough to put on the page: whether what Skyward kept of it
//! can still be read where it kept it, which is what decides whether it can
//! start at all.
//!
//! The checks themselves live where the partition is, in `install`, and this
//! is only what they answer with: a list of what they found, in the order it
//! matters.

/// What was found wrong. Empty when nothing was.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Health {
    pub problems: Vec<String>,
}

impl Health {
    /// Nothing was found wrong.
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }

    /// What to put on the page: the problems one after another, and nothing
    /// where there are none.
    pub fn said(&self) -> Option<String> {
        match self.problems.is_empty() {
            true => None,
            false => Some(self.problems.join(" · ")),
        }
    }
}

//! The optional local block list (spec M3-01, R5): numbers that must never
//! be in a saved file, whatever the scrubber did.

use std::path::{Path, PathBuf};

/// Numbers that must not appear in any file. `Debug` prints only how many.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct BlockList(Vec<String>);

/// Why a block list can't be used. No message repeats a number.
#[derive(Debug, thiserror::Error)]
pub enum BlockListError {
    /// The list is inside the repository, where it could be committed.
    #[error("the block list is inside the repository: keep it somewhere else")]
    InsideRepository,
    /// The file can't be read.
    #[error("can't read the block list {path}: {source}")]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
    /// A line holds something else than one number.
    #[error("line {line} of the block list is not a phone number")]
    NotANumber {
        /// The line, from 1.
        line: usize,
    },
    /// A number so short that it would match by chance.
    #[error("the number on line {line} of the block list is too short (under 5 digits)")]
    TooShort {
        /// The line, from 1.
        line: usize,
    },
    /// The list has no number, so it would protect nothing.
    #[error("the block list has no numbers")]
    Empty,
}

impl std::fmt::Debug for BlockList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BlockList({} numbers)", self.0.len())
    }
}

impl BlockList {
    /// Reads the list at `path`, which must be outside the repository that
    /// holds `out`.
    ///
    /// # Errors
    ///
    /// [`BlockListError`].
    pub fn read(_path: &Path, _out: &Path) -> Result<Self, BlockListError> {
        Ok(Self::default())
    }

    /// Parses a list: one number per line, in any spelling (`+`, spaces,
    /// dots, dashes and brackets are skipped). Blank lines and lines that
    /// start with `#` are ignored.
    ///
    /// # Errors
    ///
    /// [`BlockListError`], naming the line.
    pub fn parse(_text: &str) -> Result<Self, BlockListError> {
        Ok(Self::default())
    }

    /// Whether `text` holds any listed number, also written with spaces,
    /// dots, dashes or brackets between its digits.
    pub(crate) fn matches(&self, _text: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "# the owner's numbers\n\n+1 (202) 555-0143\n 12025550199 \n";

    fn list() -> BlockList {
        BlockList::parse(LIST).expect("a good list")
    }

    #[test]
    fn a_listed_number_is_found_in_any_spelling() {
        for text in [
            "\"12025550143@c.us\"",
            "x1202555014399",
            "call +1 202 555 0143",
            "1-202-555-0143",
            "1.202.555.0143",
            "{\"n\": 12025550199}",
        ] {
            assert!(list().matches(text), "{text}");
        }
    }

    #[test]
    fn other_numbers_are_not_found() {
        for text in [
            "",
            "00000000001@c.us",
            "\"a\": 1202,\n\"b\": 5550143",
            "12025550144",
        ] {
            assert!(!list().matches(text), "{text}");
        }
        assert!(!BlockList::default().matches("12025550143"));
    }

    #[test]
    fn a_bad_list_is_refused_and_the_error_names_only_the_line() {
        let cases = [
            (
                "12025550143\nAlice 12025550143\n",
                "line 2",
                "not a phone number",
            ),
            ("# x\n٠٧٥٠١٢٣٤٥٦٧\n", "line 2", "not a phone number"),
            ("12 34\n", "line 1", "too short"),
            ("# nothing\n\n", "no numbers", ""),
            ("", "no numbers", ""),
        ];
        for (text, place, why) in cases {
            let error = BlockList::parse(text).expect_err(text).to_string();
            assert!(error.contains(place) && error.contains(why), "{error}");
            assert!(
                !error.contains("Alice") && !error.contains("12025550143"),
                "{error}"
            );
        }
    }

    #[test]
    fn debug_output_never_shows_a_number() {
        assert_eq!(format!("{:?}", list()), "BlockList(2 numbers)");
    }

    /// R5: the list is kept outside the repository.
    #[test]
    fn a_list_inside_the_repository_is_refused() {
        let root =
            std::env::temp_dir().join(format!("switchloft-block-list-{}", std::process::id()));
        let out = root.join("repo/tools/fixtures");
        std::fs::create_dir_all(&out).expect("the folders");
        std::fs::create_dir_all(root.join("repo/.git")).expect("the folders");
        let inside = root.join("repo/numbers.txt");
        let outside = root.join("numbers.txt");
        for path in [&inside, &outside] {
            std::fs::write(path, LIST).expect("the list");
        }
        let results = (
            BlockList::read(&inside, &out),
            BlockList::read(&outside, &out),
            BlockList::read(&root.join("missing.txt"), &out),
        );
        std::fs::remove_dir_all(&root).expect("clean up");
        assert!(matches!(results.0, Err(BlockListError::InsideRepository)));
        assert_eq!(results.1.expect("a good list"), list());
        assert!(matches!(results.2, Err(BlockListError::Read { .. })));
    }
}

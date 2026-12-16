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
    pub fn read(path: &Path, out: &Path) -> Result<Self, BlockListError> {
        let read_error = |source| BlockListError::Read {
            path: path.to_owned(),
            source,
        };
        // Both without links and `..`, so that the comparison holds.
        let real = path.canonicalize().map_err(read_error)?;
        if repository_of(out).is_some_and(|repository| real.starts_with(repository)) {
            return Err(BlockListError::InsideRepository);
        }
        Self::parse(&std::fs::read_to_string(&real).map_err(read_error)?)
    }

    /// Parses a list: one number per line, in any spelling (`+`, spaces,
    /// dots, dashes and brackets are skipped). Blank lines and lines that
    /// start with `#` are ignored.
    ///
    /// # Errors
    ///
    /// [`BlockListError`], naming the line.
    pub fn parse(text: &str) -> Result<Self, BlockListError> {
        let mut numbers = Vec::new();
        for (line, number) in (1..).zip(text.lines()) {
            let number = number.trim();
            if number.is_empty() || number.starts_with('#') {
                continue;
            }
            if !number
                .chars()
                .all(|c| c.is_ascii_digit() || is_separator(c))
            {
                return Err(BlockListError::NotANumber { line });
            }
            let digits: String = number.chars().filter(char::is_ascii_digit).collect();
            if digits.len() < MIN_DIGITS {
                return Err(BlockListError::TooShort { line });
            }
            numbers.push(digits);
        }
        if numbers.is_empty() {
            return Err(BlockListError::Empty);
        }
        Ok(Self(numbers))
    }

    /// Whether `text` holds any listed number, also written with spaces,
    /// dots, dashes or brackets between its digits.
    pub(crate) fn matches(&self, text: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        // Separators go and everything else stays, so digits of two values
        // never come together.
        let joined: String = text.chars().filter(|&c| !is_separator(c)).collect();
        self.0.iter().any(|number| joined.contains(number.as_str()))
    }
}

/// The shortest number a list may hold.
const MIN_DIGITS: usize = 5;

/// What people put between the digits of a phone number.
fn is_separator(c: char) -> bool {
    matches!(c, '+' | ' ' | '.' | '-' | '(' | ')' | '/')
}

/// The root of the Git repository or worktree that holds `path`, which may
/// not exist yet.
fn repository_of(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    let existing = absolute
        .ancestors()
        .find_map(|folder| folder.canonicalize().ok())?;
    let root = existing
        .ancestors()
        .find(|folder| folder.join(".git").exists())?;
    Some(root.to_owned())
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

    /// People type a number as it is dialled at home, so a list with country
    /// codes has to find that too. (+44 20 7946 0xxx is kept for fiction.)
    #[test]
    fn a_number_listed_with_its_country_code_is_found_in_its_local_forms() {
        let cases: [(&str, &[&str]); 3] = [
            ("+1 (202) 555-0143", &["202 555 0143", "(202) 555-0143"]),
            (
                "+964 750 123 4567",
                &["0750 123 4567", "07501234567", "750.123.4567"],
            ),
            (
                "0044 20 7946 0958",
                &["020 7946 0958", "+44 (0)20 7946 0958", "442079460958"],
            ),
        ];
        for (listed, forms) in cases {
            let list = BlockList::parse(listed).expect("a good list");
            for form in forms {
                assert!(list.matches(&format!("\"call {form}\"")), "{form}");
            }
        }
    }

    /// Without its country code a short number would match by chance.
    #[test]
    fn a_short_number_is_found_only_with_its_country_code() {
        let list = BlockList::parse("+376 312 345").expect("a good list");
        assert!(list.matches("+376 312 345"));
        assert!(!list.matches("312345"));
    }

    /// Listed as dialled at home: the leading 0 is not part of an id.
    #[test]
    fn a_number_listed_with_a_leading_0_is_found_in_an_id() {
        let list = BlockList::parse("0750 123 4567").expect("a good list");
        assert!(list.matches("\"9647501234567@c.us\""));
        assert!(list.matches("0750 123 4567"));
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
            ("000 000 12\n", "line 1", "too short"),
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

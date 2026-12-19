//! The optional local block list (spec M3-01, R5): numbers that must never
//! be in a saved file, whatever the scrubber did.

use std::path::{Path, PathBuf};

/// Numbers that must not appear in any file, each as the digits that all its
/// forms have in common ([`shortest_form`]). `Debug` prints only how many.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct BlockList(Vec<String>);

/// Why a block list can't be used. No message repeats a number.
#[derive(Debug, thiserror::Error)]
pub enum BlockListError {
    /// The list is inside a Git working tree, where it could be committed.
    #[error(
        "the block list is inside the Git working tree {repository}, where it could be \
         committed: keep it outside every repository"
    )]
    InsideRepository {
        /// The top folder of that working tree.
        repository: PathBuf,
    },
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
    /// More digits than a phone number has (E.164: 15): two numbers on one
    /// line would be searched for as one.
    #[error(
        "line {line} of the block list has more digits than a phone number: put one number per line"
    )]
    TooLong {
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
    /// Reads the list at `path`, which must be outside every Git working tree.
    ///
    /// # Errors
    ///
    /// [`BlockListError`].
    pub fn read(path: &Path) -> Result<Self, BlockListError> {
        let read_error = |source| BlockListError::Read {
            path: path.to_owned(),
            source,
        };
        let real = path.canonicalize().map_err(read_error)?;
        // `path` can be a link: neither it nor the list may be in a tree.
        let mut folder = std::path::absolute(path).map_err(read_error)?;
        folder.pop();
        let folder = folder.canonicalize().map_err(read_error)?;
        if let Some(repository) = working_tree_of(&real).or_else(|| working_tree_of(&folder)) {
            return Err(BlockListError::InsideRepository { repository });
        }
        Self::parse(&std::fs::read_to_string(&real).map_err(read_error)?)
    }

    /// Parses a list: one number per line with its country code, in any
    /// spelling (`+`, spaces, dots, dashes and brackets are skipped). Blank
    /// lines and lines that start with `#` are ignored.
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
            let digits = digits.trim_start_matches('0');
            if digits.len() < MIN_DIGITS {
                return Err(BlockListError::TooShort { line });
            }
            if digits.len() > MAX_DIGITS {
                return Err(BlockListError::TooLong { line });
            }
            numbers.push(shortest_form(digits).to_owned());
        }
        if numbers.is_empty() {
            return Err(BlockListError::Empty);
        }
        Ok(Self(numbers))
    }

    /// Whether `text` holds any listed number: with or without its country
    /// code, and also with spaces, dots, dashes or brackets between its digits.
    pub(crate) fn matches(&self, text: &str) -> bool {
        if self.0.is_empty() {
            return false;
        }
        // Separators go and everything else stays, so digits of two values
        // never come together.
        let joined: String = text
            .chars()
            .filter(|&c| !is_separator(c))
            .map(|c| ascii_digit(c).unwrap_or(c))
            .collect();
        self.0.iter().any(|number| joined.contains(number.as_str()))
    }
}

/// The shortest number a list may hold.
const MIN_DIGITS: usize = 5;

/// The most digits a phone number has, its country code included (E.164).
const MAX_DIGITS: usize = 15;

/// How many digits a number must have without its country code to be searched
/// for like that. Fewer would match by chance.
const MIN_LOCAL_DIGITS: usize = 7;

/// The country codes of two digits (ITU-T E.164). 1 and 7 are the only ones of
/// one digit; all others have three.
const TWO_DIGIT_CODES: [&str; 44] = [
    "20", "27", "30", "31", "32", "33", "34", "36", "39", "40", "41", "43", "44", "45", "46", "47",
    "48", "49", "51", "52", "53", "54", "55", "56", "57", "58", "60", "61", "62", "63", "64", "65",
    "66", "81", "82", "84", "86", "90", "91", "92", "93", "94", "95", "98",
];

/// How many of a number's last digits are searched for. Some forms have a
/// digit that others don't, in front of these: Brazil's mobile 9 and Mexico's
/// 1 after +52.
const LAST_DIGITS: usize = 8;

/// What every form of a number has in common: its last [`LAST_DIGITS`]
/// digits, without the country code and without the 0 that stands for it at
/// home (`0750 …`, `(0)20 …`). Whoever finds this in a text has found the
/// longer forms too. A number too short for that keeps its country code.
///
/// `digits` has no 0 in front: `00` and `0` are dialled, not part of an id.
fn shortest_form(digits: &str) -> &str {
    let code = match digits.get(..2) {
        Some(start) if start.starts_with(['1', '7']) => 1,
        Some(start) if TWO_DIGIT_CODES.contains(&start) => 2,
        _ => 3,
    };
    let local = digits.get(code..).unwrap_or_default();
    let local = local.trim_start_matches('0');
    if local.len() < MIN_LOCAL_DIGITS {
        digits
    } else {
        &local[local.len().saturating_sub(LAST_DIGITS)..]
    }
}

/// What people put between the digits of a phone number: ASCII, `_` and `,`,
/// thin and no-break spaces, dashes and the minus sign.
fn is_separator(c: char) -> bool {
    matches!(
        c,
        '+' | ' '
            | '.'
            | '-'
            | '('
            | ')'
            | '/'
            | '_'
            | ','
            | '\u{a0}'
            | '\u{2007}'
            | '\u{2009}'
            | '\u{202f}'
            | '\u{2010}'..='\u{2015}' | '\u{2212}'
    )
}

/// The ASCII digit for an Arabic, Persian or full-width one.
fn ascii_digit(c: char) -> Option<char> {
    let zero = match c {
        '0'..='9' => return Some(c),
        '\u{660}'..='\u{669}' => 0x660,
        '\u{6f0}'..='\u{6f9}' => 0x6f0,
        '\u{ff10}'..='\u{ff19}' => 0xff10,
        _ => return None,
    };
    char::from_digit(u32::from(c) - zero, 10)
}

/// The top folder of the Git repository or linked worktree that holds `path`,
/// which has no links and no `..` in it: the folder with a `.git`.
fn working_tree_of(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join(".git").symlink_metadata().is_ok())
        .map(Path::to_owned)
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

    /// Some countries put a digit in their ids that people don't dial at home,
    /// or the other way round: Brazil's 9 in front of a mobile number, and
    /// Mexico's 1 after +52.
    #[test]
    fn a_number_is_found_without_a_digit_that_only_some_forms_have() {
        for (listed, text) in [
            ("+55 11 91234 5678", "551112345678@c.us"),
            ("+55 11 1234 5678", "+55 11 91234 5678"),
            ("+52 1 55 1234 5678", "+52 55 1234 5678"),
        ] {
            let list = BlockList::parse(listed).expect("a good list");
            assert!(list.matches(text), "{listed} in {text}");
        }
    }

    /// The scrubber writes ASCII, but this is the last check before a file
    /// is written: other digits and separators count too.
    #[test]
    fn a_number_is_found_in_other_digits_and_with_other_separators() {
        let list = BlockList::parse("+964 750 123 4567").expect("a good list");
        for text in [
            "٠٧٥٠١٢٣٤٥٦٧",
            "۰۷۵۰۱۲۳۴۵۶۷",
            "０７５０１２３４５６７",
            "750_123_4567",
            "750,123,4567",
            "750\u{a0}123\u{a0}4567",
            "750\u{2013}123\u{2013}4567",
            "750\u{202f}123\u{202f}4567",
        ] {
            assert!(list.matches(text), "{text}");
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
            // Two numbers on one line would be searched as one.
            (
                "+964 750 123 4567, +964 770 765 4321\n",
                "line 1",
                "one number per line",
            ),
            (
                "+1 202 555 0143 / +1 202 555 0199\n",
                "line 1",
                "one number per line",
            ),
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

    /// R5: the list is kept outside the repository, and outside any other one
    /// too: a list in a working tree can be committed.
    #[test]
    fn a_list_inside_any_git_working_tree_is_refused() {
        let root =
            std::env::temp_dir().join(format!("switchloft-block-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // A repository, a linked worktree (its `.git` is a file) and neither.
        std::fs::create_dir_all(root.join("repo/.git")).expect("the folders");
        std::fs::create_dir_all(root.join("repo/notes/private")).expect("the folders");
        std::fs::create_dir_all(root.join("worktree")).expect("the folders");
        std::fs::create_dir_all(root.join("plain")).expect("the folders");
        std::fs::write(root.join("worktree/.git"), "gitdir: elsewhere\n").expect("the file");
        let inside = [
            "repo/numbers.txt",
            "repo/notes/private/numbers.txt",
            "worktree/numbers.txt",
        ];
        for path in inside.iter().chain(&["plain/numbers.txt"]) {
            std::fs::write(root.join(path), LIST).expect("the list");
        }
        let refused = inside.map(|path| BlockList::read(&root.join(path)));
        let accepted = BlockList::read(&root.join("plain/numbers.txt"));
        let missing = BlockList::read(&root.join("plain/missing.txt"));
        #[cfg(unix)]
        let links = {
            let link = |from: &str, to: &str| {
                let from = root.join(from);
                std::os::unix::fs::symlink(root.join(to), &from).expect("a link");
                BlockList::read(&from)
            };
            [
                link("plain/link.txt", "repo/numbers.txt"),
                link("repo/link.txt", "plain/numbers.txt"),
            ]
        };
        std::fs::remove_dir_all(&root).expect("clean up");

        assert_eq!(accepted.expect("a good list"), list());
        assert!(matches!(missing, Err(BlockListError::Read { .. })));
        let refused = refused.into_iter();
        #[cfg(unix)]
        let refused = refused.chain(links);
        for result in refused {
            let error = result.expect_err("refused");
            assert!(
                matches!(error, BlockListError::InsideRepository { .. }),
                "{error}"
            );
            let message = error.to_string();
            assert!(
                message.contains("Git") && message.contains("outside"),
                "{message}"
            );
            for number in ["555-0143", "5550199"] {
                assert!(!message.contains(number), "{message}");
            }
        }
    }
}

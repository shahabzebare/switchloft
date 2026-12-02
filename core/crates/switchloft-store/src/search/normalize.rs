//! Search normalization (spec R1, Plan §4.5): the one function that turns
//! both indexed text and query text into the form the FTS5 index holds.

use std::ops::RangeInclusive;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::{canonical_combining_class, is_combining_mark};

/// The normalization's version. Bump it whenever [`normalize_for_search`]
/// gives a different result for any text: the store then rebuilds the
/// search index the next time it opens (spec R2).
pub const NORMALIZE_VERSION: u32 = 1;

/// Options for [`normalize_for_search`].
///
/// Indexing and searching always use the store's options
/// ([`StoreOptions::search`](crate::StoreOptions::search)); changing them
/// rebuilds the index.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct NormalizeOptions {
    /// Folds teh marbuta into heh (`ة` → `ه`), so `مدرسه` finds `مدرسة`.
    /// Off by default (an open question on #31).
    pub fold_teh_marbuta: bool,
}

const ALEF: char = '\u{0627}';
const YEH: char = '\u{064A}';
const KAF: char = '\u{0643}';
const HEH: char = '\u{0647}';
const TEH_MARBUTA: char = '\u{0629}';
const TATWEEL: char = '\u{0640}';
const ZWNJ: char = '\u{200C}';
/// Fathatan to sukun, shadda included.
const HARAKAT: RangeInclusive<char> = '\u{064B}'..='\u{0652}';
/// Madda above, hamza above and hamza below: on an alef they spell آ, أ and
/// إ.
const ALEF_MARKS: RangeInclusive<char> = '\u{0653}'..='\u{0655}';

/// Normalizes `text` for the search index and for search queries (spec
/// R1):
///
/// - NFKC: compatibility forms such as the lam-alef ligature `ﻻ` become
///   their letters (`لا`), and accented letters come out composed;
/// - Arabic folding: `ي ی ى` → `ي`, `ك ک` → `ك`, `أ إ آ ٱ` → `ا`, and
///   `ة` → `ه` when [`NormalizeOptions::fold_teh_marbuta`] is set;
/// - tatweel (U+0640), harakat (U+064B–U+0652) and ZWNJ (U+200C) removed
///   (other Arabic marks, such as superscript alef U+0670, are kept: see
///   the [module docs](crate::search));
/// - lowercase;
/// - control characters (Unicode `Cc`, NUL included) turned into spaces.
///   FTS5 already splits words at them, so no search changes, but a body
///   can't fake the snippet markers and a NUL can't cut a query short.
///
/// Normalizing the result again changes nothing (AC2). Run once in the
/// order listed, those steps don't promise that: folding or a removal can
/// bring a letter and a mark together that the next NFKC composes, as in
/// `أ` + madda, which gives `ا` + madda and then `آ`. So the steps run on
/// decomposed text instead: NFKD, lowercase, the removals and the folds,
/// then NFKC. The hamza and madda marks (U+0653–U+0655) that sit on an
/// alef are dropped with the alef fold, which is what folding `أ إ آ`
/// does to them. Each step is one pass over the text.
pub fn normalize_for_search(text: &str, options: &NormalizeOptions) -> String {
    let lower = text.nfkd().collect::<String>().to_lowercase();
    let mut folded = String::with_capacity(lower.len());
    // Whether the last starter (combining class 0) was an alef: a mark
    // after it would compose with it.
    let mut after_alef = false;
    for c in lower.chars() {
        if c == TATWEEL || c == ZWNJ || HARAKAT.contains(&c) {
            continue;
        }
        let c = if c.is_control() {
            ' '
        } else {
            fold(c, options)
        };
        if canonical_combining_class(c) == 0 {
            after_alef = c == ALEF;
        } else if after_alef && ALEF_MARKS.contains(&c) {
            continue;
        }
        folded.push(c);
    }
    folded.nfkc().collect()
}

/// The Arabic letter folds.
fn fold(c: char, options: &NormalizeOptions) -> char {
    match c {
        '\u{064A}' | '\u{06CC}' | '\u{0649}' => YEH,
        '\u{0643}' | '\u{06A9}' => KAF,
        '\u{0623}' | '\u{0625}' | '\u{0622}' | '\u{0671}' => ALEF,
        TEH_MARBUTA if options.fold_teh_marbuta => HEH,
        c => c,
    }
}

/// Whether `text` has a letter or a digit. A combining mark doesn't count,
/// although Unicode calls some of them alphabetic: FTS5 doesn't index marks
/// on their own.
pub(crate) fn has_letter_or_digit(text: &str) -> bool {
    text.chars()
        .any(|c| (c.is_alphabetic() && !is_combining_mark(c)) || c.is_numeric())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const OFF: NormalizeOptions = NormalizeOptions {
        fold_teh_marbuta: false,
    };
    const ON: NormalizeOptions = NormalizeOptions {
        fold_teh_marbuta: true,
    };

    /// Checks each `(input, expected)` pair with `options`.
    fn assert_table(options: NormalizeOptions, table: &[(&str, &str)]) {
        for (input, expected) in table {
            assert_eq!(
                normalize_for_search(input, &options),
                *expected,
                "{input:?} ({})",
                code_points(input)
            );
        }
    }

    fn code_points(text: &str) -> String {
        text.chars()
            .map(|c| format!("U+{:04X}", u32::from(c)))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// AC1: fatha, damma, kasra, sukun and shadda (U+064B–U+0652) go.
    #[test]
    fn normalize_removes_harakat_and_shadda() {
        assert_table(
            OFF,
            &[
                ("مُحَمَّد", "محمد"),
                ("كَتَبَ", "كتب"),
                ("شُكْرًا", "شكرا"),
                (
                    "\u{064B}\u{064C}\u{064D}\u{064E}\u{064F}\u{0650}\u{0651}\u{0652}",
                    "",
                ),
            ],
        );
    }

    /// AC1: alef with hamza above or below, with madda, and alef wasla all
    /// become a bare alef.
    #[test]
    fn normalize_folds_hamza_and_madda_alef_forms_to_bare_alef() {
        assert_table(
            OFF,
            &[
                ("أحمد", "احمد"),
                ("إحمد", "احمد"),
                ("آحمد", "احمد"),
                ("ٱحمد", "احمد"),
                // The same letters built from a bare alef and a mark.
                ("\u{0627}\u{0654}حمد", "احمد"),
                ("\u{0627}\u{0655}حمد", "احمد"),
                ("\u{0627}\u{0653}حمد", "احمد"),
            ],
        );
    }

    /// AC1: Persian yeh and keheh become Arabic yeh and kaf; alef maqsura
    /// becomes yeh.
    #[test]
    fn normalize_folds_persian_yeh_keheh_and_alef_maqsura() {
        assert_table(
            OFF,
            &[
                ("ی", "ي"),
                ("ک", "ك"),
                ("ى", "ي"),
                ("کتاب", "كتاب"),
                ("علی", "علي"),
                ("مصطفى", "مصطفي"),
                ("يكي", "يكي"),
            ],
        );
    }

    /// AC1: tatweel (U+0640) goes.
    #[test]
    fn normalize_removes_tatweel() {
        assert_table(OFF, &[("مـرحبا", "مرحبا"), ("مــــرحـبـا", "مرحبا")]);
    }

    /// AC1: ZWNJ (U+200C) goes.
    #[test]
    fn normalize_removes_zwnj() {
        assert_table(OFF, &[("می\u{200C}خواهم", "ميخواهم"), ("a\u{200C}b", "ab")]);
    }

    /// AC1: NFKC expands the lam-alef ligatures, and the alef forms inside
    /// them fold too.
    #[test]
    fn normalize_expands_lam_alef_ligature_by_nfkc() {
        assert_table(
            OFF,
            &[
                ("\u{FEFB}", "لا"),
                ("\u{FEFC}", "لا"),
                ("\u{FEF7}", "لا"),
                ("\u{FEF9}", "لا"),
                ("\u{FEF5}", "لا"),
                // Other compatibility forms: full-width Latin, the fi ligature.
                ("ＡＢＣ", "abc"),
                ("\u{FB01}le", "file"),
            ],
        );
    }

    /// AC1: Latin is lowercased, and accented letters come out composed
    /// (NFKC), as FTS5's `remove_diacritics` expects.
    #[test]
    fn normalize_lowercases_latin() {
        assert_table(
            OFF,
            &[
                ("HeLLo", "hello"),
                ("CAFÉ", "caf\u{00E9}"),
                ("Cafe\u{0301}", "caf\u{00E9}"),
                ("ÀÉÎÕÜ", "àéîõü"),
            ],
        );
    }

    /// AC1: teh marbuta folds into heh only with the option on, and the
    /// option is off by default.
    #[test]
    fn teh_marbuta_folds_only_when_the_option_is_on() {
        assert_eq!(NormalizeOptions::default(), OFF);
        assert_table(OFF, &[("مدرسة", "مدرسة"), ("مدرسه", "مدرسه")]);
        assert_table(ON, &[("مدرسة", "مدرسه"), ("مدرسه", "مدرسه")]);
    }

    /// Control characters become spaces. FTS5 already splits words at them,
    /// so no search changes; but a body can't fake the snippet markers
    /// (U+0002, U+0003), and a NUL can't cut a query or a snippet short.
    #[test]
    fn normalize_turns_control_characters_into_spaces() {
        assert_table(
            OFF,
            &[
                ("a\u{0}b", "a b"),
                ("\u{2}x\u{3}", " x "),
                ("one\ttwo\nthree\r", "one two three "),
                ("\u{7F}\u{85}", "  "),
            ],
        );
    }

    /// AC2: inputs where R1's four steps, run once in their listed order,
    /// give text that the same steps change again. Each one is stable here.
    #[test]
    fn normalize_is_stable_where_one_pass_of_the_literal_steps_is_not() {
        let cases: &[(&str, &str)] = &[
            // Hamza alef + madda: NFKC keeps both, folding then leaves
            // alef + madda, which NFKC composes to آ the next time.
            ("\u{0623}\u{0653}", "\u{0627}"),
            // Alef maqsura + hamza above: folding to yeh makes ئ next time.
            ("\u{0649}\u{0654}", "\u{0626}"),
            // Yeh, tatweel, hamza: removing the tatweel makes ئ next time.
            ("\u{064A}\u{0640}\u{0654}", "\u{0626}"),
            // Alef, ZWNJ, madda: removing the ZWNJ makes آ next time.
            ("\u{0627}\u{200C}\u{0653}", "\u{0627}"),
            // Latin: removing the ZWNJ, or lowercasing, makes a new
            // composition possible.
            ("a\u{200C}\u{0301}", "\u{00E1}"),
            ("J\u{030C}", "\u{01F0}"),
            ("\u{0130}\u{0316}", "i\u{0316}\u{0307}"),
            // Several alef marks in a row.
            ("\u{0627}\u{0654}\u{0653}\u{0654}\u{0653}", "\u{0627}"),
        ];
        for options in [OFF, ON] {
            for (input, expected) in cases {
                let once = normalize_for_search(input, &options);
                assert_eq!(
                    once,
                    *expected,
                    "{} gives {}",
                    code_points(input),
                    code_points(&once)
                );
                assert_eq!(
                    normalize_for_search(&once, &options),
                    once,
                    "{} is stable",
                    code_points(input)
                );
            }
        }
    }

    /// Open question 2 on #31, not answered yet: R1 removes only the
    /// harakat (U+064B–U+0652), so superscript alef (U+0670), the Quranic
    /// marks (U+0610–U+061A, U+06D6–U+06ED) and the other Arabic marks
    /// (U+0656–U+065F) are kept, and so are hamza and madda (U+0653–U+0655)
    /// on letters they don't compose with. Pinned so that a change is
    /// deliberate: if the owner wants them removed, these rows change.
    #[test]
    fn normalize_keeps_superscript_alef_and_quranic_marks() {
        assert_table(
            OFF,
            &[
                ("الرحم\u{0670}ن", "الرحم\u{0670}ن"),
                ("ه\u{0670}ذا", "ه\u{0670}ذا"),
                // The shadda goes; the superscript alef stays.
                ("الل\u{0651}\u{0670}ه", "الل\u{0670}ه"),
                ("محمد\u{0610}", "محمد\u{0610}"),
                ("قال\u{06D6}", "قال\u{06D6}"),
                ("مال\u{06E1}ك", "مال\u{06E1}ك"),
                ("ب\u{0656}", "ب\u{0656}"),
                ("ب\u{0654}", "ب\u{0654}"),
            ],
        );
    }

    /// R5, R7: letters and digits of any script count; marks, punctuation,
    /// symbols, spaces and controls don't.
    #[test]
    fn has_letter_or_digit_ignores_marks_and_punctuation() {
        for text in ["a", "Z", "٣", "7", "ب", "x!", "\"a", "ﻻ", "中", "ä"] {
            assert!(has_letter_or_digit(text), "{text:?}");
        }
        for text in [
            "",
            " ",
            "\"",
            "*",
            "(",
            ")",
            "-",
            "؟",
            "،",
            "\u{064E}",
            "\u{0670}",
            "\u{0301}",
            "\u{0}",
            "\u{2}\u{3}",
            "😀",
        ] {
            assert!(!has_letter_or_digit(text), "{}", code_points(text));
        }
    }

    /// Letters, marks and controls the normalization treats specially, with
    /// Latin characters whose case or composition is unusual.
    const TRICKY: &[char] = &[
        '\u{0627}', '\u{0623}', '\u{0625}', '\u{0622}', '\u{0671}', '\u{064A}', '\u{06CC}',
        '\u{0649}', '\u{0626}', '\u{0643}', '\u{06A9}', '\u{0629}', '\u{0647}', '\u{06C0}',
        '\u{0648}', '\u{0624}', '\u{06D2}', '\u{06D3}', '\u{0644}', '\u{0645}', '\u{062D}',
        '\u{062F}', '\u{0640}', '\u{200C}', '\u{200D}', '\u{064B}', '\u{064E}', '\u{0650}',
        '\u{0651}', '\u{0652}', '\u{0653}', '\u{0654}', '\u{0655}', '\u{0656}', '\u{0670}',
        '\u{0610}', '\u{06D6}', '\u{FEFB}', '\u{FEF7}', '\u{FEF5}', '\u{FDF2}', '\u{FC5E}', 'a',
        'A', 'J', 'I', 'i', '\u{0130}', '\u{0131}', '\u{03A3}', '\u{03C2}', '\u{1E9E}', '\u{212A}',
        '\u{2126}', '\u{0301}', '\u{0316}', '\u{030C}', '\u{0307}', '\u{0345}', ' ', '\u{0}',
        '\u{2}', '\u{3}', '"', '*',
    ];

    proptest! {
        /// AC2: any text, controls and unassigned code points included.
        #[test]
        fn prop_normalizing_twice_equals_once_for_any_text(
            chars in proptest::collection::vec(any::<char>(), 0..64),
            fold_teh_marbuta in any::<bool>(),
        ) {
            let text: String = chars.into_iter().collect();
            let options = NormalizeOptions { fold_teh_marbuta };
            let once = normalize_for_search(&text, &options);
            prop_assert_eq!(normalize_for_search(&once, &options), once);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]

        /// AC2: text made of the characters most likely to break it.
        #[test]
        fn prop_normalizing_twice_equals_once_for_arabic_marks_and_letters(
            picks in proptest::collection::vec(0..TRICKY.len(), 0..24),
            fold_teh_marbuta in any::<bool>(),
        ) {
            let text: String = picks.into_iter().map(|n| TRICKY[n]).collect();
            let options = NormalizeOptions { fold_teh_marbuta };
            let once = normalize_for_search(&text, &options);
            prop_assert_eq!(normalize_for_search(&once, &options), once);
        }
    }
}

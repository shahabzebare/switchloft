import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/text/text_direction.dart';
import 'package:switchloft/core/text/text_direction_table.g.dart';

// Spec P0-09: AC4 (R7, R8).

void main() {
  group('firstStrongDirection (R7)', () {
    const ltr = StrongDirection.ltr;
    const rtl = StrongDirection.rtl;
    final cases = <(String, String, StrongDirection?)>[
      ('Arabic', 'مرحبا بالعالم', rtl),
      ('Hebrew', 'שלום עולם', rtl),
      ('English', 'Hello world', ltr),
      ('digits only', '12345 678', null),
      ('emoji only', '😀🎉👍', null),
      ('empty', '', null),
      ('a leading URL, then Arabic', 'https://example.com مرحبا', ltr),
      ('an @ mention, then Arabic', '@123456 مرحبا', rtl),
      ('Arabic-Indic digits, then English', '١٢٣ hello', ltr),
      ('punctuation and spaces, then Arabic', '... ! مرحبا', rtl),
      ('a supplementary-plane R letter (Phoenician)', '\u{10900}', rtl),
      (
        'an unassigned code point in the Arabic block defaults to AL',
        '\u{1EEFF}',
        rtl,
      ),
      (
        'an unassigned code point outside RTL blocks defaults to L',
        '\u{0378}',
        ltr,
      ),
      ('a reserved tag code point is BN, not strong', '\u{E0080}', null),
      ('an isolate pair is skipped', '\u{2067}مرحبا\u{2069} hello', ltr),
      ('an LRI pair is skipped', '\u{2066}hello\u{2069} مرحبا', rtl),
      ('an FSI pair is skipped', '\u{2068}hello\u{2069} مرحبا', rtl),
      (
        'nested isolates are skipped',
        '\u{2066}a\u{2067}ب\u{2069}c\u{2069} مرحبا',
        rtl,
      ),
      (
        'an unmatched isolate skips to the end of the paragraph',
        '\u{2067}hello',
        null,
      ),
      (
        'a new paragraph ends an unmatched isolate',
        '\u{2067}hello\nمرحبا',
        rtl,
      ),
      ('a PDI with no initiator is ignored', '\u{2069}hello', ltr),
      (
        'a first paragraph with no strong character defers to the next',
        '123\nمرحبا',
        rtl,
      ),
    ];
    for (final (name, input, expected) in cases) {
      test(name, () => expect(firstStrongDirection(input), expected));
    }
  });

  group('strongDirectionOf', () {
    test('letters are strong, digits and marks are not', () {
      expect(strongDirectionOf(0x41), StrongDirection.ltr); // A
      expect(strongDirectionOf(0x05D0), StrongDirection.rtl); // Hebrew alef (R)
      expect(
        strongDirectionOf(0x0627),
        StrongDirection.rtl,
      ); // Arabic alef (AL)
      expect(strongDirectionOf(0x30), isNull); // 0 (EN)
      expect(strongDirectionOf(0x0661), isNull); // Arabic-Indic one (AN)
      expect(strongDirectionOf(0x064B), isNull); // fathatan (NSM)
      expect(strongDirectionOf(0x20), isNull); // space (WS)
      expect(strongDirectionOf(0x10FFFF + 1), isNull);
      expect(strongDirectionOf(-1), isNull);
    });
  });

  group('the generated table (R8)', () {
    test('names its Unicode version', () {
      expect(bidiUnicodeVersion, matches(RegExp(r'^\d+\.\d+\.\d+$')));
    });

    test('holds sorted, non-overlapping, merged triples', () {
      expect(strongBidiRanges, isNotEmpty);
      expect(strongBidiRanges.length % 3, 0);
      var previousEnd = -1;
      int? previousDirection;
      for (var k = 0; k < strongBidiRanges.length; k += 3) {
        final start = strongBidiRanges[k];
        final end = strongBidiRanges[k + 1];
        final direction = strongBidiRanges[k + 2];
        expect(start, greaterThan(previousEnd));
        expect(end, greaterThanOrEqualTo(start));
        expect(end, lessThanOrEqualTo(0x10FFFF));
        expect(direction, anyOf(0, 1));
        if (start == previousEnd + 1) {
          expect(
            direction,
            isNot(previousDirection),
            reason: 'unmerged at $start',
          );
        }
        previousEnd = end;
        previousDirection = direction;
      }
    });
  });
}

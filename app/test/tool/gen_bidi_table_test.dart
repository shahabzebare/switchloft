import 'package:flutter_test/flutter_test.dart';

import '../../tool/gen_bidi_table.dart';

// Spec P0-09: R8. The generator reads DerivedBidiClass.txt, applies its
// @missing defaults, and keeps only the strong classes (L, R, AL).

const sample = '''
# DerivedBidiClass-99.1.0.txt
# Date: 2099-01-02, 03:04:05 GMT
# © 2099 Unicode®, Inc.

# @missing: 0000..10FFFF; Left_To_Right
# @missing: 0590..05FF; Right_To_Left
# @missing: 0600..07BF; Arabic_Letter
# @missing: 20A0..20CF; European_Terminator

# Bidi_Class=European_Number
0030..0039    ; EN # Nd  [10] DIGIT ZERO..DIGIT NINE

# Bidi_Class=Right_To_Left
05D0..05EA    ; R # Lo  [27] HEBREW LETTER ALEF..HEBREW LETTER TAV

# Bidi_Class=Arabic_Number
0660..0669    ; AN # Nd  [10] ARABIC-INDIC DIGIT ZERO..ARABIC-INDIC DIGIT NINE

# Bidi_Class=Left_To_Right
0800          ; L # Lo       A MADE-UP LEFT-TO-RIGHT LETTER

# Bidi_Class=Arabic_Letter
0900..0901    ; AL # Lo   [2] MADE-UP ARABIC LETTERS
''';

void main() {
  test('reads the version and date from the header', () {
    final table = parseDerivedBidiClass(sample);
    expect(table.version, '99.1.0');
    expect(table.date, '2099-01-02, 03:04:05 GMT');
  });

  test('applies @missing defaults, then explicit values, and merges runs', () {
    expect(parseDerivedBidiClass(sample).ranges, const [
      StrongRange(0x0000, 0x002F, rtl: false),
      // 0030..0039 are EN: not strong.
      StrongRange(0x003A, 0x058F, rtl: false),
      // R (default) and R (explicit) merge into one run, then AL joins it.
      StrongRange(0x0590, 0x065F, rtl: true),
      // 0660..0669 are AN: not strong.
      StrongRange(0x066A, 0x07BF, rtl: true),
      StrongRange(0x07C0, 0x08FF, rtl: false),
      StrongRange(0x0900, 0x0901, rtl: true),
      StrongRange(0x0902, 0x209F, rtl: false),
      // 20A0..20CF default to ET: not strong.
      StrongRange(0x20D0, 0x10FFFF, rtl: false),
    ]);
  });

  test('rejects a file without a version line', () {
    expect(
      () => parseDerivedBidiClass('# @missing: 0000..10FFFF; Left_To_Right\n'),
      throwsFormatException,
    );
  });

  test('renders a Dart file with the version in its header', () {
    final dart = renderTable(parseDerivedBidiClass(sample));
    expect(dart, contains('DerivedBidiClass-99.1.0.txt'));
    expect(dart, contains("const String bidiUnicodeVersion = '99.1.0';"));
    expect(dart, contains('0x0590, 0x065F, 1,'));
    expect(dart, contains('0x20D0, 0x10FFFF, 0,'));
    expect(dart, contains('// dart format off'));
  });
}

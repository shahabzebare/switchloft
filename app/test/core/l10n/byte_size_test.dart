// Sizes as people read them (spec M3-13, design notes): by 1,024, with at
// most one decimal, in the language's words and digits.
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/byte_size.dart';
import 'package:switchloft/core/l10n/l10n.dart';

final _en = lookupAppLocalizations(const Locale('en'));
final _ar = lookupAppLocalizations(const Locale('ar'));

String _english(int bytes) => formatByteSize(bytes, _en, 'en');

void main() {
  test('below 1 KB, a size is in bytes', () {
    expect(_english(0), '0 B');
    expect(_english(49), '49 B');
    expect(_english(1023), '1,023 B');
    expect(_english(-5), '0 B');
  });

  test('from 1 KB, a size is in KB, MB or GB of 1,024 each', () {
    expect(_english(1024), '1 KB');
    expect(_english(1536), '1.5 KB');
    expect(_english(512 * 1024 * 1024), '512 MB');
    expect(_english(1024 * 1024 * 1024), '1 GB');
    expect(_english(2 * 1024 * 1024 * 1024), '2 GB');
    expect(_english(1288490189), '1.2 GB');
    expect(_english(10 * 1024 * 1024 * 1024), '10 GB');
    expect(_english(2048 * 1024 * 1024 * 1024), '2,048 GB');
  });

  test('a size that rounds up to 1,024 of one unit is 1 of the next', () {
    expect(_english(1024 * 1024 - 1), '1 MB');
    expect(_english(1024 * 1024 * 1024 - 1), '1 GB');
  });

  test("in Arabic, the words are Arabic and the number is the locale's", () {
    final number = NumberFormat.decimalPattern('ar')..maximumFractionDigits = 1;
    expect(formatByteSize(49, _ar, 'ar'), '${number.format(49)} بايت');
    expect(
      formatByteSize(1288490189, _ar, 'ar'),
      '${number.format(1.2)} غيغابايت',
    );
    expect(
      formatByteSize(512 * 1024 * 1024, _ar, 'ar'),
      '${number.format(512)} ميغابايت',
    );
  });
}

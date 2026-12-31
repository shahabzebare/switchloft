import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import 'gen/app_localizations.dart';

/// How many of one unit make the next: sizes go by 1,024 (spec M3-13), so
/// the cache's default of 2 GiB reads "2 GB".
const int _step = 1024;

/// [bytes] as people read a size: in bytes below 1 KB, else in KB, MB or GB
/// of 1,024 each, with at most one decimal, in [l10n]'s words and with the
/// digits and separators of [locale] (a language tag, such as `ar`). Less
/// than 0 reads as 0.
String formatByteSize(int bytes, AppLocalizations l10n, String locale) {
  if (bytes < _step) {
    final whole = NumberFormat.decimalPattern(locale);
    return l10n.byteSizeBytes(whole.format(bytes < 0 ? 0 : bytes));
  }
  final number = NumberFormat.decimalPattern(locale)..maximumFractionDigits = 1;
  final units = [
    l10n.byteSizeKilobytes,
    l10n.byteSizeMegabytes,
    l10n.byteSizeGigabytes,
  ];
  var value = bytes / _step;
  var unit = 0;
  // A value that rounds up to 1,024 reads in the next unit: "1 MB", never
  // "1,024 KB".
  while (unit < units.length - 1 && (value * 10).round() >= _step * 10) {
    value /= _step;
    unit += 1;
  }
  return units[unit](number.format(value));
}

/// Sizes in this context's language.
extension ByteSizeContext on BuildContext {
  /// [bytes] as [formatByteSize] reads it, in this context's locale.
  String byteSize(int bytes) => formatByteSize(
    bytes,
    AppLocalizations.of(this),
    Localizations.localeOf(this).toLanguageTag(),
  );
}

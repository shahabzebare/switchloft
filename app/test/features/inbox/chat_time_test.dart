// The time of an inbox row (spec M3-09, R9): HH:mm today, "Yesterday", the
// weekday within 7 days, a short date before, with intl in the app's
// language.
import 'package:flutter_test/flutter_test.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/features/inbox/ui/chat_time.dart';

/// Unix seconds of a local time.
int _ts(DateTime time) => time.millisecondsSinceEpoch ~/ 1000;

void main() {
  setUpAll(initializeDateFormatting);

  // Friday, 25 December 2026, 15:30, local time.
  final now = DateTime(2026, 12, 25, 15, 30);

  String format(DateTime time, String locale) => formatChatTime(
    _ts(time),
    now: now,
    locale: locale,
    yesterday: lookupAppLocalizations(Locale(locale)).inboxYesterday,
  );

  test('in English', () {
    expect(format(DateTime(2026, 12, 25, 9, 5), 'en'), '09:05');
    expect(format(DateTime(2026, 12, 25), 'en'), '00:00', reason: 'midnight');
    expect(format(DateTime(2026, 12, 24, 23, 59), 'en'), 'Yesterday');
    expect(format(DateTime(2026, 12, 24), 'en'), 'Yesterday');
    expect(format(DateTime(2026, 12, 23, 12), 'en'), 'Wednesday');
    expect(format(DateTime(2026, 12, 19, 8), 'en'), 'Saturday');
    expect(format(DateTime(2026, 12, 18, 23, 59), 'en'), '12/18/2026');
    expect(format(DateTime(2025, 3, 2, 10), 'en'), '3/2/2025');
  });

  test('in Arabic', () {
    final ar = lookupAppLocalizations(const Locale('ar'));
    // intl writes Arabic with Western digits, and marks around the date's
    // slashes so they stay in order.
    expect(format(DateTime(2026, 12, 25, 9, 5), 'ar'), '09:05');
    expect(format(DateTime(2026, 12, 24, 23, 59), 'ar'), ar.inboxYesterday);
    expect(format(DateTime(2026, 12, 23, 12), 'ar'), 'الأربعاء');
    expect(format(DateTime(2026, 12, 19, 8), 'ar'), 'السبت');
    expect(
      format(DateTime(2026, 12, 18, 23, 59), 'ar'),
      '18\u200f/12\u200f/2026',
    );
  });

  test('no message has no time', () {
    expect(
      formatChatTime(0, now: now, locale: 'en', yesterday: 'Yesterday'),
      '',
    );
  });

  test('a time after today, from a clock that is ahead, is a date', () {
    expect(format(DateTime(2026, 12, 26, 1), 'en'), '12/26/2026');
  });
}

import 'package:intl/intl.dart';

/// The time an inbox row shows for [ts], in Unix seconds, at [now] (spec
/// M3-09, R9), in [locale]: `HH:mm` today, [yesterday] for yesterday, the
/// weekday within the last 7 days, and a short date before that, or after
/// today. Nothing for 0, which is no message. By the local clock.
String formatChatTime(
  int ts, {
  required DateTime now,
  required String locale,
  required String yesterday,
}) {
  if (ts == 0) return '';
  final time = DateTime.fromMillisecondsSinceEpoch(ts * 1000);
  final days = _day(now).difference(_day(time)).inDays;
  return switch (days) {
    0 => DateFormat.Hm(locale).format(time),
    1 => yesterday,
    > 1 && < 7 => DateFormat.EEEE(locale).format(time),
    _ => DateFormat.yMd(locale).format(time),
  };
}

/// The calendar day of [time], at noon UTC: whole days apart, whatever the
/// daylight saving time.
DateTime _day(DateTime time) =>
    DateTime.utc(time.year, time.month, time.day, 12);

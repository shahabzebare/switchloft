/// The time an inbox row shows for [ts], in Unix seconds, at [now] (spec
/// M3-09, R9), in [locale]: `HH:mm` today, [yesterday] for yesterday, the
/// weekday within the last 7 days, and a short date before that. Nothing
/// for 0, which is no message.
String formatChatTime(
  int ts, {
  required DateTime now,
  required String locale,
  required String yesterday,
}) => '';

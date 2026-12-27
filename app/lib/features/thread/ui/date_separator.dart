import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';

/// The label of [day], a local calendar day, at [now] (spec M3-10, R3), in
/// [locale]: [today], [yesterday], the weekday within the last 7 days, and
/// the date before that, or after today.
String dateSeparatorLabel(
  DateTime day, {
  required DateTime now,
  required String locale,
  required String today,
  required String yesterday,
}) {
  final days = _noon(now).difference(_noon(day)).inDays;
  return switch (days) {
    0 => today,
    1 => yesterday,
    > 1 && < 7 => DateFormat.EEEE(locale).format(day),
    _ => DateFormat.yMMMd(locale).format(day),
  };
}

/// The calendar day of [time], at noon UTC: whole days apart, whatever the
/// daylight saving time.
DateTime _noon(DateTime time) =>
    DateTime.utc(time.year, time.month, time.day, 12);

/// A day's label between the messages of two local days (spec M3-10, R3):
/// a small pill in the middle of the thread.
class DateSeparator extends StatelessWidget {
  /// The separator of [day], as it reads at [now].
  const DateSeparator({super.key, required this.day, required this.now});

  /// The local day.
  final DateTime day;

  /// The time now.
  final DateTime now;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final label = dateSeparatorLabel(
      day,
      now: now,
      locale: Localizations.localeOf(context).toLanguageTag(),
      today: l10n.threadToday,
      yesterday: l10n.threadYesterday,
    );
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(vertical: 8),
      child: Center(
        child: Semantics(
          header: true,
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: colors.surface,
              borderRadius: const BorderRadius.all(Radius.circular(8)),
              border: Border.all(color: colors.line),
            ),
            child: Padding(
              padding: const EdgeInsetsDirectional.symmetric(
                horizontal: 10,
                vertical: 4,
              ),
              child: Text(
                label,
                style: Theme.of(context).textTheme.labelMedium
                    ?.copyWith(color: colors.ink2),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

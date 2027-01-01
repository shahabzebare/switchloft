import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../data/settings_repository.dart';

/// "Send read receipts" (spec M3-18, R1): a switch on a card of its own, with
/// one line under its name that says what off means. Keyed by its setting's
/// key. The Privacy section gives it the stored value and stores each turn.
class ReadReceiptsSwitch extends StatelessWidget {
  /// The switch, showing [value]; [onChanged] stores a turn.
  const ReadReceiptsSwitch({
    super.key,
    required this.value,
    required this.onChanged,
  });

  /// Whether read receipts go.
  final bool value;

  /// Called with the new value when the user turns the switch.
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    return Material(
      color: colors.surface,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.all(Radius.circular(12)),
        side: BorderSide(color: colors.line),
      ),
      child: SwitchListTile(
        key: const ValueKey(SettingKeys.sendReadReceipts),
        value: value,
        onChanged: onChanged,
        title: Text(
          l10n.settingsPrivacySendReadReceipts,
          style: TextStyle(color: colors.ink),
        ),
        subtitle: Text(
          l10n.settingsPrivacySendReadReceiptsNote,
          style: text.bodySmall?.copyWith(color: colors.ink2),
        ),
      ),
    );
  }
}

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../data/settings_repository.dart';
import '../state/privacy.dart';
import 'read_receipts_switch.dart';

/// Privacy (spec M3-19, R7): the two switches of the core's presence policy
/// on a card, and one line under it that says why they exist. Each switch
/// is keyed by its setting's key. Under them, "Send read receipts" (spec
/// M3-18, R1).
class PrivacySection extends ConsumerWidget {
  /// The section.
  const PrivacySection({super.key});

  /// Runs [store]; when the switch can't be stored, a message says so.
  Future<void> _store(
    BuildContext context,
    Future<void> Function() store,
  ) async {
    try {
      await store();
    } on BridgeError {
      if (!context.mounted) return;
      _sayNotStored(context);
    } on Object catch (error) {
      // Not the core's error, so a bug. Its type only: its text could say
      // anything.
      debugPrint(
        'Switchloft: a privacy switch was not stored: ${error.runtimeType}',
      );
      if (!context.mounted) return;
      _sayNotStored(context);
    }
  }

  void _sayNotStored(BuildContext context) {
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(context.l10n.settingsPrivacySaveFailed)),
    );
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final colors = context.colors;
    final privacy = ref.watch(privacySettingsProvider);
    final notifier = ref.read(privacySettingsProvider.notifier);
    final text = Theme.of(context).textTheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Material(
          color: colors.surface,
          clipBehavior: Clip.antiAlias,
          shape: RoundedRectangleBorder(
            borderRadius: const BorderRadius.all(Radius.circular(12)),
            side: BorderSide(color: colors.line),
          ),
          child: Column(
            children: [
              SwitchListTile(
                key: const ValueKey(SettingKeys.keepPhoneNotifications),
                value: privacy.keepPhoneNotifications,
                onChanged: (keep) => _store(
                  context,
                  () => notifier.setKeepPhoneNotifications(keep),
                ),
                title: Text(
                  l10n.settingsPrivacyKeepPhoneNotifications,
                  style: TextStyle(color: colors.ink),
                ),
              ),
              Divider(height: 1, color: colors.line),
              SwitchListTile(
                key: const ValueKey(SettingKeys.onlineOnFocus),
                value: privacy.onlineOnFocus,
                onChanged: (online) =>
                    _store(context, () => notifier.setOnlineOnFocus(online)),
                title: Text(
                  l10n.settingsPrivacyOnlineOnFocus,
                  style: TextStyle(color: colors.ink),
                ),
              ),
            ],
          ),
        ),
        Padding(
          padding: const EdgeInsetsDirectional.fromSTEB(4, 12, 4, 0),
          child: Text(
            l10n.settingsPrivacyOnlineNote,
            style: text.bodySmall?.copyWith(color: colors.ink2),
          ),
        ),
        const SizedBox(height: 24),
        ReadReceiptsSwitch(
          value: privacy.sendReadReceipts,
          onChanged: (send) =>
              _store(context, () => notifier.setSendReadReceipts(send)),
        ),
      ],
    );
  }
}

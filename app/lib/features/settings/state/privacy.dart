import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../data/settings_repository.dart';
import 'startup_settings.dart';

part 'privacy.g.dart';

/// The two privacy switches of the presence policy (spec M3-19, R7). The
/// core reads the stored values when it decides; these are what the
/// switches show.
@immutable
final class PrivacySettings {
  /// The defaults, unless given: the phone keeps notifying, and the account
  /// isn't shown online on focus.
  const PrivacySettings({
    this.keepPhoneNotifications = true,
    this.onlineOnFocus = false,
  });

  /// The switches from their stored JSON values. One that is missing or
  /// isn't a bool is its default, as in the core.
  factory PrivacySettings.fromStored({
    Object? keepPhoneNotifications,
    Object? onlineOnFocus,
  }) => PrivacySettings(
    keepPhoneNotifications: keepPhoneNotifications is bool
        ? keepPhoneNotifications
        : true,
    onlineOnFocus: onlineOnFocus is bool ? onlineOnFocus : false,
  );

  /// Whether the core tells WhatsApp that the account is offline while the
  /// app isn't used (R2).
  final bool keepPhoneNotifications;

  /// Whether the core tells WhatsApp that the account is online when the
  /// window is used again (R4).
  final bool onlineOnFocus;

  /// These settings with the given switches changed.
  PrivacySettings copyWith({
    bool? keepPhoneNotifications,
    bool? onlineOnFocus,
  }) => PrivacySettings(
    keepPhoneNotifications:
        keepPhoneNotifications ?? this.keepPhoneNotifications,
    onlineOnFocus: onlineOnFocus ?? this.onlineOnFocus,
  );

  @override
  bool operator ==(Object other) =>
      other is PrivacySettings &&
      other.keepPhoneNotifications == keepPhoneNotifications &&
      other.onlineOnFocus == onlineOnFocus;

  @override
  int get hashCode => Object.hash(keepPhoneNotifications, onlineOnFocus);

  @override
  String toString() =>
      'PrivacySettings(keepPhoneNotifications: $keepPhoneNotifications, '
      'onlineOnFocus: $onlineOnFocus)';
}

/// The privacy switches: `privacySettingsProvider`. They start as stored.
@Riverpod(keepAlive: true)
class PrivacySettingsNotifier extends _$PrivacySettingsNotifier {
  @override
  PrivacySettings build() => ref.watch(startupSettingsProvider).privacy;

  /// The user turned "Keep phone notifications" on or off: the switch moves
  /// at once, and the value is stored. Throws the core's `BridgeError` when
  /// it can't be stored; the switch goes back then, because the core goes by
  /// the stored value.
  Future<void> setKeepPhoneNotifications(bool keep) => _store(
    SettingKeys.keepPhoneNotifications,
    keep,
    (settings, value) => settings.copyWith(keepPhoneNotifications: value),
  );

  /// The user turned "Show me online while Switchloft is focused" on or off,
  /// as [setKeepPhoneNotifications] does.
  Future<void> setOnlineOnFocus(bool online) => _store(
    SettingKeys.onlineOnFocus,
    online,
    (settings, value) => settings.copyWith(onlineOnFocus: value),
  );

  Future<void> _store(
    String key,
    bool value,
    PrivacySettings Function(PrivacySettings settings, bool value) apply,
  ) async {
    state = apply(state, value);
    try {
      await ref.read(settingsRepositoryProvider).write(key, value);
    } on Object {
      state = apply(state, !value);
      rethrow;
    }
  }
}

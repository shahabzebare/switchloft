import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../data/settings_repository.dart';
import 'startup_settings.dart';

part 'privacy.g.dart';

/// The two privacy switches of the presence policy (spec M3-19, R7), and
/// read receipts (spec M3-18, R1). The core reads the stored values when it
/// decides; these are what the switches show.
@immutable
final class PrivacySettings {
  /// The defaults, unless given: the phone keeps notifying, the account
  /// isn't shown online on focus, and read receipts go.
  const PrivacySettings({
    this.keepPhoneNotifications = true,
    this.onlineOnFocus = false,
    this.sendReadReceipts = true,
  });

  /// The switches from their stored JSON values. One that is missing or
  /// isn't a bool is its default, as in the core.
  factory PrivacySettings.fromStored({
    Object? keepPhoneNotifications,
    Object? onlineOnFocus,
    Object? sendReadReceipts,
  }) => PrivacySettings(
    keepPhoneNotifications: keepPhoneNotifications is bool
        ? keepPhoneNotifications
        : true,
    onlineOnFocus: onlineOnFocus is bool ? onlineOnFocus : false,
    sendReadReceipts: sendReadReceipts is bool ? sendReadReceipts : true,
  );

  /// Whether the core tells WhatsApp that the account is offline while the
  /// app isn't used (R2).
  final bool keepPhoneNotifications;

  /// Whether the core tells WhatsApp that the account is online when the
  /// window is used again (R4).
  final bool onlineOnFocus;

  /// Whether marking a chat read tells WhatsApp, so the sender sees blue
  /// ticks (spec M3-18, R1). Off, the thread offers "Mark as read on phone"
  /// (R4).
  final bool sendReadReceipts;

  /// These settings with the given switches changed.
  PrivacySettings copyWith({
    bool? keepPhoneNotifications,
    bool? onlineOnFocus,
    bool? sendReadReceipts,
  }) => PrivacySettings(
    keepPhoneNotifications:
        keepPhoneNotifications ?? this.keepPhoneNotifications,
    onlineOnFocus: onlineOnFocus ?? this.onlineOnFocus,
    sendReadReceipts: sendReadReceipts ?? this.sendReadReceipts,
  );

  @override
  bool operator ==(Object other) =>
      other is PrivacySettings &&
      other.keepPhoneNotifications == keepPhoneNotifications &&
      other.onlineOnFocus == onlineOnFocus &&
      other.sendReadReceipts == sendReadReceipts;

  @override
  int get hashCode =>
      Object.hash(keepPhoneNotifications, onlineOnFocus, sendReadReceipts);

  @override
  String toString() =>
      'PrivacySettings(keepPhoneNotifications: $keepPhoneNotifications, '
      'onlineOnFocus: $onlineOnFocus, sendReadReceipts: $sendReadReceipts)';
}

/// The privacy switches: `privacySettingsProvider`. They start as stored.
@Riverpod(keepAlive: true)
class PrivacySettingsNotifier extends _$PrivacySettingsNotifier {
  @override
  PrivacySettings build() => ref.watch(startupSettingsProvider).privacy;

  /// For each switch's key, the value it had before its first turn here,
  /// then the value of each write that went through: what the store holds.
  final Map<String, bool> _stored = {};

  /// For each switch's key, how many turns there were.
  final Map<String, int> _turns = {};

  /// The user turned "Keep phone notifications" on or off: the switch moves
  /// at once, and the value is stored. Throws the core's `BridgeError` when
  /// it can't be stored; the switch goes back to the stored value then,
  /// because the core goes by it, unless a later turn of the switch is on
  /// its way: the store gets that one next.
  Future<void> setKeepPhoneNotifications(bool keep) => _store(
    SettingKeys.keepPhoneNotifications,
    keep,
    (settings) => settings.keepPhoneNotifications,
    (settings, value) => settings.copyWith(keepPhoneNotifications: value),
  );

  /// The user turned "Show me online while Switchloft is focused" on or off,
  /// as [setKeepPhoneNotifications] does.
  Future<void> setOnlineOnFocus(bool online) => _store(
    SettingKeys.onlineOnFocus,
    online,
    (settings) => settings.onlineOnFocus,
    (settings, value) => settings.copyWith(onlineOnFocus: value),
  );

  /// The user turned "Send read receipts" on or off (spec M3-18, R1), as
  /// [setKeepPhoneNotifications] does.
  Future<void> setSendReadReceipts(bool send) => _store(
    SettingKeys.sendReadReceipts,
    send,
    (settings) => settings.sendReadReceipts,
    (settings, value) => settings.copyWith(sendReadReceipts: value),
  );

  /// Writes run one at a time, in order (see `SettingsRepository.write`), so
  /// when a write ends, every earlier one has ended too, and [_stored] holds
  /// the value from before this write.
  Future<void> _store(
    String key,
    bool value,
    bool Function(PrivacySettings settings) read,
    PrivacySettings Function(PrivacySettings settings, bool value) apply,
  ) async {
    final before = _stored.putIfAbsent(key, () => read(state));
    final turn = (_turns[key] ?? 0) + 1;
    _turns[key] = turn;
    state = apply(state, value);
    try {
      await ref.read(settingsRepositoryProvider).write(key, value);
      _stored[key] = value;
    } on Object {
      if (_turns[key] == turn) state = apply(state, _stored[key] ?? before);
      rethrow;
    }
  }
}

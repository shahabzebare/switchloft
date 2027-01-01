import 'dart:convert';

import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'settings_repository.g.dart';

/// The keys of the settings that the app stores (spec M1-19).
abstract final class SettingKeys {
  /// Light, dark or system: `"light"`, `"dark"` or `"system"` (R2).
  static const String theme = 'appearance.theme';

  /// The app's language: `"en"`, `"ar"` or `"system"` (R3).
  static const String language = 'language';

  /// Whether the core tells WhatsApp that the account is offline while the
  /// app isn't used, so the phone keeps notifying: a bool, `true` when it
  /// was never stored (spec M3-19, R2). The core reads it too.
  static const String keepPhoneNotifications =
      'privacy.keep_phone_notifications';

  /// Whether the core tells WhatsApp that the account is online when the
  /// window is used again: a bool, `false` when it was never stored (spec
  /// M3-19, R4). The core reads it too.
  static const String onlineOnFocus = 'privacy.online_on_focus';

  /// Whether marking a chat read tells WhatsApp, so the sender sees blue
  /// ticks: a bool, `true` when it was never stored (spec M3-18, R1). The
  /// core reads it.
  static const String sendReadReceipts = 'privacy.send_read_receipts';

  /// The most bytes the media cache holds: a JSON integer (spec M3-13, R3).
  /// The core evicts down to a lower one as it is stored (R4).
  static const String mediaCacheMaxBytes = 'storage.media_cache_max_bytes';

  /// Whether videos download as soon as they come: a JSON bool, off when
  /// missing (spec M3-13, R5; spec M3-12, R3).
  static const String autoDownloadVideo = 'media.auto_download_video';
}

/// The user's settings in the core's `settings` table, through `get_settings`
/// and `set_setting` (spec M1-19). Each value is JSON text, so later
/// settings, such as privacy switches or the cache size, use the same table.
class SettingsRepository {
  /// Settings stored by [core].
  SettingsRepository(this._core);

  final CoreApi _core;

  /// The last write; the next one waits for it.
  Future<void> _lastWrite = Future.value();

  /// Every stored setting: its JSON text by key.
  Future<Map<String, String>> readAll() async => {
    for (final setting in await _core.getSettings())
      setting.name: setting.valueJson,
  };

  /// Stores [value], as JSON, under [key]. Throws the core's [BridgeError]
  /// when it can't.
  ///
  /// Writes run one at a time, in the order they were asked for, so the
  /// last choice is the one stored: two calls to the core could otherwise
  /// finish in either order.
  Future<void> write(String key, Object? value) {
    final json = jsonEncode(value);
    final write = _lastWrite.then((_) => _core.setSetting(key, json));
    // The next write waits for this one, whether it fails or not.
    _lastWrite = write.then<void>((_) {}, onError: (Object _) {});
    return write;
  }
}

/// The app's [SettingsRepository], on the core it talks to.
@Riverpod(keepAlive: true)
SettingsRepository settingsRepository(Ref ref) =>
    SettingsRepository(ref.watch(coreApiProvider));

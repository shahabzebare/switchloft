import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../data/settings_repository.dart';

part 'storage.g.dart';

const int _mib = 1024 * 1024;
const int _gib = 1024 * _mib;

/// The limits the media cache can have (spec M3-13, R3), smallest first:
/// 512 MB, 1 GB, 2 GB, 5 GB and 10 GB, by 1,024. The one list of them.
const List<int> mediaCacheLimits = [
  512 * _mib,
  1 * _gib,
  2 * _gib,
  5 * _gib,
  10 * _gib,
];

/// What Settings › Storage shows (spec M3-13, R2, R5).
@immutable
final class StorageState {
  /// The usage, and the video switch.
  const StorageState({required this.usage, required this.autoDownloadVideo});

  /// How much disk Switchloft uses, and the cache's limit, as the core
  /// counts them.
  final StorageUsageDto usage;

  /// Whether videos download as soon as they come (R5).
  final bool autoDownloadVideo;

  /// This state with [usage] or [autoDownloadVideo] changed.
  StorageState copyWith({StorageUsageDto? usage, bool? autoDownloadVideo}) =>
      StorageState(
        usage: usage ?? this.usage,
        autoDownloadVideo: autoDownloadVideo ?? this.autoDownloadVideo,
      );

  @override
  bool operator ==(Object other) =>
      other is StorageState &&
      other.usage == usage &&
      other.autoDownloadVideo == autoDownloadVideo;

  @override
  int get hashCode => Object.hash(usage, autoDownloadVideo);

  @override
  String toString() =>
      'StorageState(${usage.mediaBytes} of ${usage.capBytes} bytes, '
      'autoDownloadVideo: $autoDownloadVideo)';
}

/// The usage with the cache's limit changed.
StorageUsageDto _withLimit(StorageUsageDto usage, int limit) => StorageUsageDto(
  mediaBytes: usage.mediaBytes,
  mediaFiles: usage.mediaFiles,
  dbBytes: usage.dbBytes,
  capBytes: limit,
);

/// No retry on its own: the sizes are read on this computer, so a read that
/// failed fails again at once. The section says so, with a button that reads
/// them again.
Duration? _readOnce(int retryCount, Object error) => null;

/// Settings › Storage: `storageProvider`. It reads the usage and the video
/// switch when the section opens (R2), and nothing keeps them once it is
/// gone, so the next time it opens reads them again.
@Riverpod(retry: _readOnce)
class StorageNotifier extends _$StorageNotifier {
  /// How many turns of the video switch there were.
  int _videoTurns = 0;

  @override
  Future<StorageState> build() async {
    final core = ref.watch(coreApiProvider);
    final usage = await core.storageUsage();
    final stored = await ref.watch(settingsRepositoryProvider).readAll();
    return StorageState(
      usage: usage,
      autoDownloadVideo: _isTrue(stored[SettingKeys.autoDownloadVideo]),
    );
  }

  /// The user picked [bytes] as the cache's limit (R3): it shows at once,
  /// and is stored. The core evicts down to a lower one before the write
  /// returns (R4); the usage is read again then, also when the write
  /// failed, so the section shows what is stored. Throws the core's
  /// `BridgeError` when it can't be stored.
  Future<void> setLimit(int bytes) async {
    final shown = state.value;
    if (shown != null) {
      state = AsyncData(shown.copyWith(usage: _withLimit(shown.usage, bytes)));
    }
    try {
      await ref
          .read(settingsRepositoryProvider)
          .write(SettingKeys.mediaCacheMaxBytes, bytes);
    } finally {
      await _readUsage();
    }
  }

  /// The user turned "Download videos automatically" on or off (R5): it
  /// moves at once, and is stored. Throws the core's `BridgeError` when it
  /// can't be stored; the switch goes back then, unless a later turn is on
  /// its way: the store gets that one next.
  Future<void> setAutoDownloadVideo(bool on) async {
    final shown = state.value;
    if (shown == null) return;
    final before = shown.autoDownloadVideo;
    final turn = ++_videoTurns;
    state = AsyncData(shown.copyWith(autoDownloadVideo: on));
    try {
      await ref
          .read(settingsRepositoryProvider)
          .write(SettingKeys.autoDownloadVideo, on);
    } on Object {
      final now = state.value;
      if (ref.mounted && turn == _videoTurns && now != null) {
        state = AsyncData(now.copyWith(autoDownloadVideo: before));
      }
      rethrow;
    }
  }

  /// Clears the media cache (R6) and reads the usage again, also when the
  /// clear failed: some files may have gone. Returns what the core did
  /// (R7). Throws the core's `BridgeError` when it failed.
  Future<ClearResultDto> clear() async {
    try {
      return await ref.read(coreApiProvider).clearMediaCache();
    } finally {
      await _readUsage();
    }
  }

  /// Reads the usage again. When it can't be read, the section keeps what
  /// it shows.
  Future<void> _readUsage() async {
    try {
      final usage = await ref.read(coreApiProvider).storageUsage();
      final shown = state.value;
      if (ref.mounted && shown != null) {
        state = AsyncData(shown.copyWith(usage: usage));
      }
    } on Object catch (error) {
      // Its type only: the text could say anything.
      debugPrint(
        'Switchloft: the storage usage was not read: ${error.runtimeType}',
      );
    }
  }
}

/// Whether [json] is the JSON `true`: anything else, or nothing, is off.
bool _isTrue(String? json) {
  if (json == null) return false;
  try {
    return jsonDecode(json) == true;
  } on FormatException {
    return false;
  }
}

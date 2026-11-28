import '../../src/rust/api/spike.dart';

/// Where the thread spike gets its messages (spec P0-10). Tests use a fake.
abstract interface class ThreadSource {
  /// Up to [limit] messages older than [beforePk], newest first. With no
  /// [beforePk], the newest messages. Fewer than [limit] means there is
  /// nothing older.
  Future<List<SpikeMessageDto>> page({int? beforePk, required int limit});
}

/// Pages through the fixture chat in [dir] with the Rust spike API (R1).
class BridgeThreadSource implements ThreadSource {
  BridgeThreadSource(this.dir);

  /// A `generated/tenk` fixture folder.
  final String dir;

  Future<SpikeChatInfo>? _opened;

  @override
  Future<List<SpikeMessageDto>> page({
    int? beforePk,
    required int limit,
  }) async {
    try {
      await (_opened ??= spikeOpenChat(dir: dir));
    } catch (_) {
      _opened = null; // let a retry open it again
      rethrow;
    }
    return spikePage(beforePk: beforePk, limit: limit);
  }
}

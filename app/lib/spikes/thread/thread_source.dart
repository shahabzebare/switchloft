import '../../src/rust/api/spike.dart';

/// Where the thread spike gets its messages (specs P0-10 and P0-11). Tests
/// use a fake.
abstract interface class ThreadSource {
  /// Up to [limit] messages older than [beforePk], newest first. With no
  /// [beforePk], the newest messages. Fewer than [limit] means there is
  /// nothing older.
  Future<List<SpikeMessageDto>> page({int? beforePk, required int limit});

  /// Up to [limit] messages newer than [afterPk], oldest first. Fewer than
  /// [limit] means the newest message is among them (P0-11 R3).
  Future<List<SpikeMessageDto>> newer({
    required int afterPk,
    required int limit,
  });

  /// The message with [pk] and up to [radius] messages on each side of it
  /// (P0-11 R1).
  Future<SpikeWindow> around(int pk, {required int radius});

  /// The pk of the first message sent at or after [ts] (Unix seconds), or
  /// null when every message is older (P0-11 R7).
  Future<int?> firstPkOnOrAfter(int ts);

  /// How many messages the chat has. Their pks run from 1 to this number.
  Future<int> messageCount();
}

/// Pages through the fixture chat in [dir] with the Rust spike API (P0-10
/// R1, P0-11 R1).
class BridgeThreadSource implements ThreadSource {
  BridgeThreadSource(this.dir);

  /// A `generated/tenk` fixture folder.
  final String dir;

  Future<SpikeChatInfo>? _opened;

  /// Opens the chat once. A failed open is tried again on the next call.
  Future<SpikeChatInfo> _open() async {
    try {
      return await (_opened ??= spikeOpenChat(dir: dir));
    } catch (_) {
      _opened = null;
      rethrow;
    }
  }

  @override
  Future<List<SpikeMessageDto>> page({
    int? beforePk,
    required int limit,
  }) async {
    await _open();
    return spikePage(beforePk: beforePk, limit: limit);
  }

  @override
  Future<List<SpikeMessageDto>> newer({
    required int afterPk,
    required int limit,
  }) async {
    await _open();
    return spikePageNewer(afterPk: afterPk, limit: limit);
  }

  @override
  Future<SpikeWindow> around(int pk, {required int radius}) async {
    await _open();
    return spikeMessagesAround(pk: pk, radius: radius);
  }

  @override
  Future<int?> firstPkOnOrAfter(int ts) async {
    await _open();
    return spikeFirstPkOnOrAfter(ts: ts);
  }

  @override
  Future<int> messageCount() async => (await _open()).messageCount;
}

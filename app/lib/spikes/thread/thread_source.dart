import '../../src/rust/api/spike.dart';

/// Where the thread spike gets its messages (spec P0-10).
abstract interface class ThreadSource {
  /// Up to [limit] messages older than [beforePk], newest first.
  Future<List<SpikeMessageDto>> page({int? beforePk, required int limit});
}

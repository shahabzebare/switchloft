import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'spike_flags.g.dart';

/// Whether the spike pages are shown: in debug builds, and in builds made
/// with `--dart-define=SPIKES=1` (spec P0-06, and P0-10 R10). #73 removes the
/// spikes.
bool spikesEnabled({
  bool debug = kDebugMode,
  String define = const String.fromEnvironment('SPIKES'),
}) => debug || define == '1';

/// Whether the inbox placeholder shows the Spikes entry: [spikesEnabled].
/// Golden tests turn it off, as release builds have it.
@Riverpod(keepAlive: true)
bool showSpikes(Ref ref) => spikesEnabled();

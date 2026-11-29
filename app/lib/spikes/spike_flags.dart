import 'package:flutter/foundation.dart';

/// Whether the spike pages are shown: in debug builds, and in builds made
/// with `--dart-define=SPIKES=1` (spec P0-06, and P0-10 R10). #73 removes the
/// spikes.
bool spikesEnabled({
  bool debug = kDebugMode,
  String define = const String.fromEnvironment('SPIKES'),
}) => debug || define == '1';

import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'thread_clock.g.dart';

/// What the thread tells the day by, for its date separators (spec M3-10,
/// R3). Tests and goldens set a fixed one.
@Riverpod(keepAlive: true)
DateTime Function() threadClock(Ref ref) => DateTime.now;

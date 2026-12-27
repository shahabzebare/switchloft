import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'inbox_clock.g.dart';

/// What the inbox tells the time by, for its rows' times (spec M3-09, R9).
/// Tests and goldens set a fixed one.
@Riverpod(keepAlive: true)
DateTime Function() inboxClock(Ref ref) => DateTime.now;

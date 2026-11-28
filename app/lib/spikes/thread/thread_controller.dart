import 'package:flutter/foundation.dart';

import '../../src/rust/api/spike.dart';
import 'thread_source.dart';

/// The loaded messages of the thread spike (spec P0-10). Stub.
class ThreadController extends ChangeNotifier {
  ThreadController(this.source, {this.pageSize = 50});

  final ThreadSource source;
  final int pageSize;

  List<SpikeMessageDto> get messages => const [];
  bool get loading => false;
  bool get reachedOldest => false;
  Object? get error => null;

  Future<void> loadOlder() async {}
  Future<void> retry() async {}
  SpikeMessageDto addMessage(String body) => throw UnimplementedError();
  int? indexOfPk(int pk) => null;
}

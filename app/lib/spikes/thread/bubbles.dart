import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';

import '../../src/rust/api/spike.dart';

/// Opens a link outside the app.
typedef LinkLauncher = Future<bool> Function(Uri uri);

/// Counts its live instances, so tests can check disposal. Stub.
class LinkTapRecognizer extends TapGestureRecognizer {
  @visibleForTesting
  static int debugLiveCount = -1;
}

/// One message in the thread spike (spec P0-10). Stub.
class MessageBubble extends StatelessWidget {
  const MessageBubble({
    super.key,
    required this.message,
    required this.maxWidth,
    this.launchLink,
  });

  final SpikeMessageDto message;
  final double maxWidth;
  final LinkLauncher? launchLink;

  @override
  Widget build(BuildContext context) => const SizedBox();
}

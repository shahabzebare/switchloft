import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import 'text_bubble.dart';

/// A chat's thread (spec M3-10).
class ThreadView extends StatelessWidget {
  /// The thread of [chat].
  const ThreadView({
    super.key,
    required this.chat,
    this.group = false,
    this.launchLink = launchLinkExternally,
  });

  /// The chat.
  final ChatRef chat;

  /// Whether it is a group: received messages show their sender.
  final bool group;

  /// Opens a tapped link.
  final LinkLauncher launchLink;

  @override
  Widget build(BuildContext context) => const SizedBox.expand();
}

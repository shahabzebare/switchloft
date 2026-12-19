import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../bridge/core_api.dart';

part 'core_status.g.dart';

/// What the shell knows about the core: its servers, whether it has listed
/// them, and what went wrong.
@immutable
final class CoreStatus {
  /// A status.
  const CoreStatus({this.servers = const {}, this.isReady = false, this.error});

  /// The servers it knows, by id.
  final Map<String, ServerDto> servers;

  /// Whether the servers were listed.
  final bool isReady;

  /// What went wrong, if anything did.
  final Object? error;
}

/// The core's status, from its first list of servers and then its events.
@riverpod
class CoreStatusNotifier extends _$CoreStatusNotifier {
  @override
  CoreStatus build() => const CoreStatus();
}

/// One line about the core at the bottom of the shell: how many servers it
/// has, or what went wrong.
class CoreStatusBar extends ConsumerWidget {
  /// The line.
  const CoreStatusBar({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) =>
      const Text('', key: ValueKey('core-status'));
}

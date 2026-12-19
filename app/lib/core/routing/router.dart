import 'package:go_router/go_router.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../features/inbox/ui/inbox_screen.dart';

part 'router.g.dart';

/// The app's routes (spec M1-17, R1).
GoRouter createRouter() => GoRouter(
  routes: [GoRoute(path: '/', builder: (_, _) => const InboxScreen())],
);

/// The app's one router.
@Riverpod(keepAlive: true)
GoRouter router(Ref ref) {
  final router = createRouter();
  ref.onDispose(router.dispose);
  return router;
}

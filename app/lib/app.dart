import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'core/routing/router.dart';
import 'core/theme/theme.dart';
import 'core/window.dart';
import 'features/settings/state/theme_mode.dart';

/// The Switchloft application widget: the shell's routes in the Switchloft
/// theme (spec M1-17).
///
/// It needs a `ProviderScope` above it that sets the core: see
/// `runSwitchloft`.
class SwitchloftApp extends ConsumerWidget {
  /// The app.
  const SwitchloftApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    return MaterialApp.router(
      title: kWindowTitle,
      debugShowCheckedModeBanner: false,
      themeMode: ref.watch(themeModeProvider),
      theme: switchloftTheme(Brightness.light),
      darkTheme: switchloftTheme(Brightness.dark),
      routerConfig: ref.watch(routerProvider),
    );
  }
}

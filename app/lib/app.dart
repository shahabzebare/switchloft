import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'core/l10n/l10n.dart';
import 'core/routing/router.dart';
import 'core/theme/theme.dart';
import 'core/window.dart';
import 'features/settings/state/locale.dart';
import 'features/settings/state/theme_mode.dart';
import 'features/thread/state/window_focus.dart';
import 'platform/window_activity.dart';

/// The Switchloft application widget: the shell's routes in the Switchloft
/// theme (spec M1-17), in English or Arabic (spec M1-18). Every click,
/// scroll and key press in it is input for the core's presence policy (spec
/// M3-19, R1).
///
/// It needs a `ProviderScope` above it that sets the core: see
/// `runSwitchloft`.
class SwitchloftApp extends ConsumerWidget {
  /// The app.
  const SwitchloftApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    // Tells the core whether the window shows, from the start (spec M3-10,
    // R7). Listened to, so its changes rebuild nothing here.
    ref.listen(windowFocusProvider, (_, _) {});
    return UserInputListener(
      onInput: () => ref.read(windowActivityProvider).userInput(),
      child: _app(ref),
    );
  }

  Widget _app(WidgetRef ref) {
    return MaterialApp.router(
      title: kWindowTitle,
      debugShowCheckedModeBanner: false,
      themeMode: ref.watch(themeModeProvider),
      theme: switchloftTheme(Brightness.light),
      darkTheme: switchloftTheme(Brightness.dark),
      // No locale follows the system: resolveAppLocale picks the language.
      locale: ref.watch(localeProvider).locale,
      localizationsDelegates: appLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      localeListResolutionCallback: resolveAppLocale,
      routerConfig: ref.watch(routerProvider),
    );
  }
}

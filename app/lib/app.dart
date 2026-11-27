import 'package:material_ui/material_ui.dart';

import 'src/rust/api.dart' show UiEventBatch;

import 'core/window.dart';

/// The Switchloft application widget.
///
/// For now it shows a placeholder home screen (spec P0-04, R9). Theme tokens,
/// routing and the app shell arrive with M1-17.
class SwitchloftApp extends StatelessWidget {
  const SwitchloftApp({super.key, this.events});

  /// The push stream from the Rust core (`uiEvents()`); null in tests that
  /// don't need it. (Stub for the red step: not shown yet.)
  final Stream<UiEventBatch>? events;

  static const Color _seed = Color(0xFF008069); // brand deep teal

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: kWindowTitle,
      debugShowCheckedModeBanner: false,
      themeMode: ThemeMode.system,
      theme: ThemeData(
        colorSchemeSeed: _seed,
        brightness: Brightness.light,
        fontFamily: 'Inter',
      ),
      darkTheme: ThemeData(
        colorSchemeSeed: _seed,
        brightness: Brightness.dark,
        fontFamily: 'Inter',
      ),
      home: const PlaceholderHome(),
    );
  }
}

/// Placeholder home screen: shows the brand fonts and follows the system
/// light or dark mode. No business logic. Its strings move to ARB files with
/// localization in M1-18.
class PlaceholderHome extends StatelessWidget {
  const PlaceholderHome({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return Scaffold(
      body: Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              'Switchloft',
              key: const ValueKey<String>('wordmark'),
              style: TextStyle(
                fontFamily: 'BricolageGrotesque',
                fontWeight: FontWeight.w800,
                fontSize: 56,
                letterSpacing: -1.1,
                color: colors.onSurface,
              ),
            ),
            const SizedBox(height: 12),
            Text(
              'All your sessions under one roof.',
              key: const ValueKey<String>('english'),
              style: TextStyle(
                fontFamily: 'Inter',
                fontSize: 18,
                color: colors.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 8),
            Text(
              'كل جلساتك تحت سقف واحد.',
              key: const ValueKey<String>('arabic'),
              textDirection: TextDirection.rtl,
              style: TextStyle(
                fontFamily: 'NotoSansArabic',
                fontSize: 18,
                color: colors.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 20),
            Text(
              '447700900519@c.us · WAHA 2026.10.1',
              key: const ValueKey<String>('mono'),
              style: TextStyle(
                fontFamily: 'JetBrainsMono',
                fontSize: 13,
                color: colors.primary,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

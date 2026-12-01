import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'core/theme/emoji_font.dart';
import 'core/window.dart';
import 'spikes/spike_flags.dart';
import 'spikes/spikes_page.dart';
import 'src/rust/api.dart' show BridgeError, UiEventBatch;

/// The app theme: brand teal seed and Inter (spec P0-04), with the flags
/// font as an emoji fallback on Windows (spec P0-13, R4). Theme tokens
/// replace it in M1-17.
ThemeData switchloftTheme(Brightness brightness) => ThemeData(
  colorSchemeSeed: const Color(0xFF008069), // brand deep teal
  brightness: brightness,
  fontFamily: 'Inter',
  fontFamilyFallback: emojiFontFallback(),
);

/// The Switchloft application widget.
///
/// For now it shows a placeholder home screen (spec P0-04, R9). Theme tokens,
/// routing and the app shell arrive with M1-17.
class SwitchloftApp extends StatelessWidget {
  const SwitchloftApp({super.key, this.events});

  /// The push stream from the Rust core (`uiEvents()`). Null in tests that
  /// don't need it; the counter is then hidden.
  final Stream<UiEventBatch>? events;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: kWindowTitle,
      debugShowCheckedModeBanner: false,
      themeMode: ThemeMode.system,
      theme: switchloftTheme(Brightness.light),
      darkTheme: switchloftTheme(Brightness.dark),
      home: PlaceholderHome(events: events),
    );
  }
}

/// Placeholder home screen: shows the brand fonts and follows the system
/// light or dark mode. No business logic. Its strings move to ARB files with
/// localization in M1-18.
class PlaceholderHome extends StatelessWidget {
  const PlaceholderHome({super.key, this.events, this.showSpikes});

  /// Demo ticks from the Rust core (spec P0-05). Replaced in M1-16.
  final Stream<UiEventBatch>? events;

  /// Whether to show the Spikes entry (spec P0-10, R10). Null means
  /// [spikesEnabled].
  final bool? showSpikes;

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
            if (events case final stream?) ...[
              const SizedBox(height: 28),
              CoreTicker(events: stream),
            ],
            if (showSpikes ?? spikesEnabled()) ...[
              const SizedBox(height: 28),
              TextButton.icon(
                key: const ValueKey<String>('spikes'),
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(builder: (_) => const SpikesPage()),
                ),
                icon: const Icon(Icons.science_outlined),
                label: const Text('Spikes'),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Shows the demo ticks streamed from the Rust core: the latest tick and how
/// many batches arrived in the last second (spec P0-05, R8). Shows a bridge
/// error instead of crashing (R6), and cancels its subscription when removed,
/// which stops the ticker in Rust (R7).
class CoreTicker extends StatefulWidget {
  const CoreTicker({super.key, required this.events});

  final Stream<UiEventBatch> events;

  @override
  State<CoreTicker> createState() => _CoreTickerState();
}

class _CoreTickerState extends State<CoreTicker> {
  late final StreamSubscription<UiEventBatch> _subscription;
  Timer? _rateTimer;
  int _lastTick = 0;
  int _batchesThisSecond = 0;
  int _batchesPerSecond = 0;
  Object? _error;

  @override
  void initState() {
    super.initState();
    _subscription = widget.events.listen(_onBatch, onError: _onError);
    _rateTimer = Timer.periodic(const Duration(seconds: 1), (_) {
      setState(() {
        _batchesPerSecond = _batchesThisSecond;
        _batchesThisSecond = 0;
      });
    });
  }

  void _onBatch(UiEventBatch batch) {
    setState(() {
      // FRB's Int64List holds BigInts (same type on web and native); exact on desktop.
      if (batch.ticks.isNotEmpty) _lastTick = batch.ticks.last.toInt();
      _batchesThisSecond++;
    });
  }

  void _onError(Object error) {
    setState(() => _error = error);
  }

  @override
  void dispose() {
    unawaited(_subscription.cancel());
    _rateTimer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final mono = TextStyle(
      fontFamily: 'JetBrainsMono',
      fontSize: 13,
      color: colors.onSurfaceVariant,
    );
    final error = _error;
    if (error != null) {
      final name = error is BridgeError ? error.name : '$error';
      return Text(
        'Core error: $name',
        key: const ValueKey<String>('core-error'),
        style: mono.copyWith(color: colors.error),
      );
    }
    return Column(
      children: [
        Text(
          'Tick $_lastTick',
          key: const ValueKey<String>('ticks'),
          style: mono,
        ),
        Text(
          '$_batchesPerSecond batches/s',
          key: const ValueKey<String>('rate'),
          style: mono,
        ),
      ],
    );
  }
}

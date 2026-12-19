import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'core/bridge/core_api.dart';
import 'core/theme/emoji_font.dart';
import 'core/window.dart';
import 'spikes/spike_flags.dart';
import 'spikes/spikes_page.dart';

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
  const SwitchloftApp({super.key, this.core, this.startError});

  /// The core. Null in tests that don't need it: nothing is shown about it
  /// then.
  final CoreApi? core;

  /// Why the core didn't start.
  final BridgeError? startError;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: kWindowTitle,
      debugShowCheckedModeBanner: false,
      themeMode: ThemeMode.system,
      theme: switchloftTheme(Brightness.light),
      darkTheme: switchloftTheme(Brightness.dark),
      home: PlaceholderHome(core: core, startError: startError),
    );
  }
}

/// Placeholder home screen: shows the brand fonts and follows the system
/// light or dark mode. No business logic. Its strings move to ARB files with
/// localization in M1-18.
class PlaceholderHome extends StatelessWidget {
  const PlaceholderHome({
    super.key,
    this.core,
    this.startError,
    this.showSpikes,
  });

  /// See [SwitchloftApp.core].
  final CoreApi? core;

  /// See [SwitchloftApp.startError].
  final BridgeError? startError;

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
            if (core case final core?) ...[
              const SizedBox(height: 28),
              CoreStatus(core: core, startError: startError),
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

/// One line about the core: how many servers it has, or what went wrong. It
/// shows that the bridge works until the app shell replaces it (M1-17).
class CoreStatus extends StatefulWidget {
  const CoreStatus({super.key, required this.core, this.startError});

  final CoreApi core;

  /// Why the core didn't start.
  final BridgeError? startError;

  @override
  State<CoreStatus> createState() => CoreStatusState();
}

/// What [CoreStatus] knows about the core.
class CoreStatusState extends State<CoreStatus> {
  StreamSubscription<UiEventBatch>? _subscription;
  final Map<String, ServerDto> _servers = {};
  bool _isReady = false;
  late Object? _error = widget.startError;

  /// The servers it knows, by id.
  @visibleForTesting
  Map<String, ServerDto> get servers => Map.unmodifiable(_servers);

  @override
  void initState() {
    super.initState();
    if (_error != null) return;
    // Listen first: a change while the list is read comes as an event.
    _subscription = widget.core.uiEvents().listen(_onBatch, onError: _onError);
    unawaited(_load());
  }

  Future<void> _load() async {
    try {
      final servers = await widget.core.listServers();
      if (!mounted) return;
      setState(() {
        // An event that came first is newer than the list: it wins.
        for (final server in servers) {
          _servers.putIfAbsent(server.id, () => server);
        }
        _isReady = true;
      });
    } on BridgeError catch (error) {
      _onError(error);
    }
  }

  void _onBatch(UiEventBatch batch) {
    setState(() {
      for (final event in batch.events) {
        switch (event) {
          case UiEvent_ServerChanged(:final field0):
            _servers[field0.id] = field0;
          case UiEvent_Error(:final field0):
            _error = field0;
          default:
        }
      }
    });
  }

  void _onError(Object error) {
    if (mounted) setState(() => _error = error);
  }

  @override
  void dispose() {
    unawaited(_subscription?.cancel());
    super.dispose();
  }

  String get _text => switch (_error) {
    BridgeError(:final code, :final message) =>
      'Core error: ${code.name} ($message)',
    final Object error => 'Core error: $error',
    null when !_isReady => 'Core starting',
    null =>
      'Core ready · ${_servers.length} server${_servers.length == 1 ? '' : 's'}',
  };

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return Text(
      _text,
      key: const ValueKey<String>('core-status'),
      style: TextStyle(
        fontFamily: 'JetBrainsMono',
        fontSize: 13,
        color: _error == null ? colors.onSurfaceVariant : colors.error,
      ),
    );
  }
}

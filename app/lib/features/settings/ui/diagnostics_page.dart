import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_providers.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/links.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import '../../../core/widgets/directional_icon.dart';
import '../data/report_saver.dart';
import '../state/diagnostics.dart';
import 'settings_section.dart';

/// The name a saved report starts with.
const String kDiagnosticsFileName = 'switchloft-diagnostics.txt';

/// Settings › About › Diagnostics (spec M5-05): a preview of the exact
/// report the core builds (R6), the switch that adds the servers' and
/// sessions' names (R5), and Copy report, Save as file and Open logs
/// folder (R6, R7). The report is read when the page opens and again when a
/// server or a session's status changes (R8).
class DiagnosticsPage extends ConsumerStatefulWidget {
  /// The page.
  const DiagnosticsPage({super.key});

  /// Its route.
  static const String path = '/settings/about/diagnostics';

  /// The key of the report's preview.
  static const previewKey = ValueKey('diagnostics-preview');

  /// The key of "Include server and session names".
  static const namesKey = ValueKey('diagnostics-names');

  /// The key of "Copy report".
  static const copyKey = ValueKey('diagnostics-copy');

  /// The key of "Save as file".
  static const saveKey = ValueKey('diagnostics-save');

  /// The key of "Open logs folder".
  static const logsKey = ValueKey('diagnostics-logs');

  /// The key of the button back to About.
  static const backKey = ValueKey('diagnostics-back');

  @override
  ConsumerState<DiagnosticsPage> createState() => _DiagnosticsPageState();
}

class _DiagnosticsPageState extends ConsumerState<DiagnosticsPage> {
  void _say(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _copy(String report) async {
    final copied = context.l10n.diagnosticsCopied;
    await Clipboard.setData(ClipboardData(text: report));
    _say(copied);
  }

  Future<void> _save(ReportSaver save, String report) async {
    final l10n = context.l10n;
    try {
      final path = await save(
        suggestedName: kDiagnosticsFileName,
        typeLabel: l10n.diagnosticsFileTypeText,
        text: report,
      );
      if (path != null) _say(l10n.diagnosticsSaved);
    } on Object catch (error) {
      // Its type only: the text could name the folder.
      debugPrint('Switchloft: the report was not saved: ${error.runtimeType}');
      _say(l10n.diagnosticsSaveFailed);
    }
  }

  Future<void> _openLogs() async {
    final failed = context.l10n.diagnosticsOpenLogsFailed;
    final open = ref.read(linkOpenerProvider);
    try {
      final folder = await ref.read(coreApiProvider).logsDir();
      if (!await open(Uri.directory(folder))) _say(failed);
    } on Object catch (error) {
      debugPrint(
        'Switchloft: the logs folder did not open: ${error.runtimeType}',
      );
      _say(failed);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final language = Localizations.localeOf(context).toLanguageTag();
    final direction = switch (Directionality.of(context)) {
      TextDirection.rtl => 'rtl',
      TextDirection.ltr => 'ltr',
    };
    final provider = diagnosticsReportProvider(language, direction);
    final report = ref.watch(provider);
    // Only a report that came, and nothing newer is on its way, may be
    // copied, saved or selected: a rebuild keeps the one before, which can
    // have names the switch no longer wants.
    final settled = report.hasValue && !report.isLoading && !report.hasError;
    final shown = settled ? report.value : null;
    final stale = report.isLoading && !report.hasError ? report.value : null;
    final includeNames = ref.watch(diagnosticsIncludeNamesProvider);
    final save = ref.watch(reportSaverProvider);
    final hint = text.bodySmall?.copyWith(color: colors.ink2);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: TextButton.icon(
            key: DiagnosticsPage.backKey,
            onPressed: () => context.go(SettingsSection.about.path),
            icon: const DirectionalIcon(Icons.arrow_back, size: 18),
            label: Text(l10n.diagnosticsBack),
          ),
        ),
        const SizedBox(height: 8),
        Text(
          l10n.diagnosticsTitle,
          style: text.headlineSmall?.copyWith(color: colors.ink),
        ),
        const SizedBox(height: 12),
        Text(
          l10n.diagnosticsIntro,
          style: text.bodyMedium?.copyWith(color: colors.ink2, height: 1.5),
        ),
        const SizedBox(height: 16),
        _Card(
          child: SwitchListTile(
            key: DiagnosticsPage.namesKey,
            value: includeNames,
            onChanged: (on) =>
                ref.read(diagnosticsIncludeNamesProvider.notifier).set(on: on),
            title: Text(
              l10n.diagnosticsIncludeNames,
              style: TextStyle(color: colors.ink),
            ),
            subtitle: Text(
              // Isolated, so they read left to right in Arabic too.
              l10n.diagnosticsIncludeNamesHint(
                '\u2066server-1\u2069',
                '\u2066session-1\u2069',
              ),
              style: hint,
            ),
          ),
        ),
        const SizedBox(height: 16),
        Wrap(
          spacing: 12,
          runSpacing: 8,
          children: [
            FilledButton.icon(
              key: DiagnosticsPage.copyKey,
              onPressed: shown == null ? null : () => unawaited(_copy(shown)),
              icon: const Icon(Icons.copy_outlined, size: 18),
              label: Text(l10n.diagnosticsCopy),
            ),
            OutlinedButton.icon(
              key: DiagnosticsPage.saveKey,
              onPressed: shown == null || save == null
                  ? null
                  : () => unawaited(_save(save, shown)),
              icon: const Icon(Icons.save_alt_outlined, size: 18),
              label: Text(l10n.diagnosticsSave),
            ),
            OutlinedButton.icon(
              key: DiagnosticsPage.logsKey,
              onPressed: () => unawaited(_openLogs()),
              icon: const Icon(Icons.folder_open_outlined, size: 18),
              label: Text(l10n.diagnosticsOpenLogs),
            ),
          ],
        ),
        const SizedBox(height: 24),
        Text(
          l10n.diagnosticsPreview,
          style: text.titleSmall?.copyWith(color: colors.ink),
        ),
        const SizedBox(height: 8),
        if (report.hasError)
          _Failed(onRetry: () => ref.invalidate(provider))
        else if (shown != null)
          _Preview(key: DiagnosticsPage.previewKey, report: shown)
        else if (stale != null)
          _Preview(key: DiagnosticsPage.previewKey, report: stale, stale: true)
        else
          const Padding(
            padding: EdgeInsetsDirectional.all(24),
            child: Center(child: CircularProgressIndicator()),
          ),
      ],
    );
  }
}

/// The report as it is copied and saved: monospaced, selectable, and left
/// to right in every language, as it is English. A [stale] one, while the
/// next is on its way, is dimmed under a bar that moves, and can't be
/// selected.
class _Preview extends StatelessWidget {
  const _Preview({super.key, required this.report, this.stale = false});

  final String report;

  /// Whether a newer report is on its way.
  final bool stale;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final style = TextStyle(
      fontFamily: SwitchloftFonts.mono,
      fontSize: 12,
      height: 1.5,
      color: colors.ink,
    );
    if (!stale) {
      return _Card(
        child: Padding(
          padding: const EdgeInsetsDirectional.all(16),
          child: SelectableText(
            report,
            textDirection: TextDirection.ltr,
            style: style,
          ),
        ),
      );
    }
    return _Card(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const LinearProgressIndicator(minHeight: 2),
          Opacity(
            opacity: 0.5,
            child: Padding(
              padding: const EdgeInsetsDirectional.all(16),
              child: Text(
                report,
                textDirection: TextDirection.ltr,
                style: style,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// When the core couldn't build the report: a line that says so, and a
/// button that asks again.
class _Failed extends StatelessWidget {
  const _Failed({required this.onRetry});

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          l10n.diagnosticsLoadFailed,
          style: TextStyle(color: context.colors.ink2),
        ),
        const SizedBox(height: 12),
        OutlinedButton(onPressed: onRetry, child: Text(l10n.diagnosticsRetry)),
      ],
    );
  }
}

/// A card, as the other sections have.
class _Card extends StatelessWidget {
  const _Card({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Material(
      color: colors.surface,
      clipBehavior: Clip.antiAlias,
      shape: RoundedRectangleBorder(
        borderRadius: const BorderRadius.all(Radius.circular(12)),
        side: BorderSide(color: colors.line),
      ),
      child: child,
    );
  }
}

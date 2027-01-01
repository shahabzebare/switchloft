import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_providers.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/links.dart';
import '../../../core/theme/theme.dart';
import 'diagnostics_page.dart';

/// The project's page, as the About section shows it.
const String kProjectLink = 'github.com/shahabzebare/switchloft';

/// The project's page, as the browser opens it.
final Uri kProjectUri = Uri.https('github.com', '/shahabzebare/switchloft');

/// About (spec M1-19, R6): the app's and the core's versions, the licenses,
/// the Diagnostics page (spec M5-05, R1), the project link and the
/// disclaimer.
class AboutSection extends ConsumerWidget {
  /// The section.
  const AboutSection({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final info = ref.watch(appInfoProvider);
    final unknown = l10n.settingsAboutVersionUnknown;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          l10n.appName,
          style: text.titleLarge?.copyWith(
            color: colors.ink,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 8),
        Text(
          l10n.settingsAboutAppVersion(info?.appVersion ?? unknown),
          style: text.bodyMedium?.copyWith(color: colors.ink2),
        ),
        const SizedBox(height: 2),
        Text(
          l10n.settingsAboutCoreVersion(info?.coreVersion ?? unknown),
          style: text.bodyMedium?.copyWith(color: colors.ink2),
        ),
        const SizedBox(height: 20),
        Wrap(
          spacing: 12,
          runSpacing: 8,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            OutlinedButton(
              onPressed: () => showLicensePage(
                context: context,
                applicationName: l10n.appName,
                applicationVersion: info?.appVersion,
                // Over the whole window, rail included.
                useRootNavigator: true,
              ),
              child: Text(l10n.settingsAboutLicenses),
            ),
            OutlinedButton(
              onPressed: () => context.go(DiagnosticsPage.path),
              child: Text(l10n.settingsAboutDiagnostics),
            ),
            const _ProjectLink(),
          ],
        ),
        const SizedBox(height: 24),
        Text(
          l10n.settingsAboutDisclaimer,
          style: text.bodySmall?.copyWith(color: colors.ink3, height: 1.5),
        ),
      ],
    );
  }
}

/// The project link. It opens the project's page in the browser.
class _ProjectLink extends ConsumerWidget {
  const _ProjectLink();

  Future<void> _open(LinkOpener open) async {
    try {
      await open(kProjectUri);
    } on Exception catch (error) {
      // Nothing to do but say so in the log; the link is on screen.
      debugPrint('Switchloft: the project link did not open: $error');
    }
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) => MergeSemantics(
    child: Semantics(
      link: true,
      child: TextButton(
        onPressed: () => unawaited(_open(ref.read(linkOpenerProvider))),
        // A URL reads left to right in every language.
        child: const Text(kProjectLink, textDirection: TextDirection.ltr),
      ),
    ),
  );
}

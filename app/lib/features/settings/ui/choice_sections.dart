import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../state/locale.dart';
import '../state/theme_mode.dart';

/// Appearance (spec M1-19, R2): System, Light or Dark. A choice applies at
/// once and is stored.
class AppearanceSection extends ConsumerWidget {
  /// The section.
  const AppearanceSection({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    return SettingsChoices<ThemeMode>(
      value: ref.watch(themeModeProvider),
      options: [
        (ThemeMode.system, l10n.settingsThemeSystem),
        (ThemeMode.light, l10n.settingsThemeLight),
        (ThemeMode.dark, l10n.settingsThemeDark),
      ],
      onChosen: ref.read(themeModeProvider.notifier).choose,
    );
  }
}

/// Language (spec M1-19, R3): System, English or العربية, each language in
/// its own. A choice applies at once and is stored.
class LanguageSection extends ConsumerWidget {
  /// The section.
  const LanguageSection({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = context.l10n;
    return SettingsChoices<AppLanguage>(
      value: ref.watch(localeProvider),
      options: [
        (AppLanguage.system, l10n.settingsLanguageSystem),
        (AppLanguage.en, l10n.settingsLanguageEnglish),
        (AppLanguage.ar, l10n.settingsLanguageArabic),
      ],
      onChosen: ref.read(localeProvider.notifier).choose,
    );
  }
}

/// One choice among [options], as radio buttons on a card. Each option is
/// keyed by its value.
///
/// [onChosen] applies and stores the choice. When it can't be stored, a
/// message says so; the choice still applies until the app quits.
class SettingsChoices<T> extends StatelessWidget {
  /// The choices.
  const SettingsChoices({
    super.key,
    required this.value,
    required this.options,
    required this.onChosen,
  });

  /// The current choice.
  final T value;

  /// Each option's value and label, in order.
  final List<(T, String)> options;

  /// Applies and stores a choice; throws a [BridgeError] when it can't be
  /// stored.
  final Future<void> Function(T chosen) onChosen;

  Future<void> _choose(BuildContext context, T chosen) async {
    try {
      await onChosen(chosen);
    } on BridgeError {
      if (!context.mounted) return;
      ScaffoldMessenger.of(
        context,
      ).showSnackBar(SnackBar(content: Text(context.l10n.settingsSaveFailed)));
    }
  }

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return RadioGroup<T>(
      groupValue: value,
      onChanged: (chosen) {
        if (chosen != null && chosen != value) {
          unawaited(_choose(context, chosen));
        }
      },
      child: Material(
        color: colors.surface,
        clipBehavior: Clip.antiAlias,
        shape: RoundedRectangleBorder(
          borderRadius: const BorderRadius.all(Radius.circular(12)),
          side: BorderSide(color: colors.line),
        ),
        child: Column(
          children: [
            for (final (option, label) in options)
              RadioListTile<T>(
                key: ValueKey<T>(option),
                value: option,
                title: Text(label, style: TextStyle(color: colors.ink)),
              ),
          ],
        ),
      ),
    );
  }
}

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/byte_size.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../data/settings_repository.dart';
import '../state/storage.dart';

/// Settings › Storage (spec M3-13): the media cache's usage against its
/// limit, the limit, the video switch, the database's size and the total
/// (R2, R3, R5), and the button that clears the cache after a confirmation
/// (R6). After a clear, a line says what it freed, and how many files the OS
/// wouldn't delete (R7).
class StorageSection extends ConsumerStatefulWidget {
  /// The section.
  const StorageSection({super.key});

  /// The key of the button that clears the media cache.
  static const clearKey = ValueKey('storage-clear');

  /// The key of the confirmation's button that clears.
  static const confirmKey = ValueKey('storage-clear-confirm');

  /// The key of the confirmation's button that cancels.
  static const cancelKey = ValueKey('storage-clear-cancel');

  /// The key of the line that says what the last clear did.
  static const resultKey = ValueKey('storage-clear-result');

  /// The key of the bar of the cache's usage.
  static const barKey = ValueKey('storage-usage-bar');

  @override
  ConsumerState<StorageSection> createState() => _StorageSectionState();
}

class _StorageSectionState extends ConsumerState<StorageSection> {
  /// Whether a new limit or a clear is on its way: they can take a while,
  /// as they delete files.
  bool _busy = false;

  /// What the last clear did, until the section closes.
  ClearResultDto? _cleared;

  StorageNotifier get _notifier => ref.read(storageProvider.notifier);

  /// Runs [work] with the controls off. When it fails, a message says
  /// [failed].
  Future<void> _run(Future<void> Function() work, String failed) async {
    setState(() => _busy = true);
    try {
      await work();
    } on BridgeError {
      _say(failed);
    } on Object catch (error) {
      // Not the core's error, so a bug. Its type only: its text could say
      // anything.
      debugPrint('Switchloft: a storage action failed: ${error.runtimeType}');
      _say(failed);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  void _say(String message) {
    if (!mounted) return;
    ScaffoldMessenger.of(context)
        .showSnackBar(SnackBar(content: Text(message)));
  }

  Future<void> _setLimit(int bytes) => _run(
    () => _notifier.setLimit(bytes),
    context.l10n.settingsStorageSaveFailed,
  );

  Future<void> _setAutoDownloadVideo(bool on) async {
    try {
      await _notifier.setAutoDownloadVideo(on);
    } on Object catch (error) {
      if (error is! BridgeError) {
        debugPrint(
          'Switchloft: the video switch was not stored: ${error.runtimeType}',
        );
      }
      if (mounted) _say(context.l10n.settingsStorageSaveFailed);
    }
  }

  Future<void> _clear() async {
    final failed = context.l10n.settingsStorageClearFailed;
    if (!await _confirmClear(context) || !mounted) return;
    await _run(() async {
      final cleared = await _notifier.clear();
      if (mounted) setState(() => _cleared = cleared);
    }, failed);
  }

  @override
  Widget build(BuildContext context) {
    final storage = ref.watch(storageProvider);
    final shown = storage.value;
    if (shown != null) return _content(context, shown);
    if (storage.hasError) return _failed(context);
    return const Padding(
      padding: EdgeInsetsDirectional.all(24),
      child: Center(child: CircularProgressIndicator()),
    );
  }

  /// When the sizes can't be read: a line that says so, and a button that
  /// reads them again.
  Widget _failed(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          l10n.settingsStorageLoadFailed,
          style: TextStyle(color: colors.ink2),
        ),
        const SizedBox(height: 12),
        OutlinedButton(
          onPressed: () => ref.invalidate(storageProvider),
          child: Text(l10n.settingsStorageRetry),
        ),
      ],
    );
  }

  Widget _content(BuildContext context, StorageState storage) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final usage = storage.usage;
    final hint = text.bodySmall?.copyWith(color: colors.ink2);
    final cleared = _cleared;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Card(
          children: [
            Padding(
              padding: const EdgeInsetsDirectional.fromSTEB(16, 16, 16, 14),
              child: _CacheUsage(usage: usage, busy: _busy),
            ),
            Divider(height: 1, color: colors.line),
            Padding(
              padding: const EdgeInsetsDirectional.fromSTEB(16, 8, 12, 4),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      l10n.settingsStorageLimit,
                      style: text.bodyLarge?.copyWith(color: colors.ink),
                    ),
                  ),
                  _LimitPicker(
                    limit: usage.capBytes,
                    onPicked: _busy ? null : _setLimit,
                  ),
                ],
              ),
            ),
            Padding(
              padding: const EdgeInsetsDirectional.fromSTEB(16, 0, 16, 14),
              child: Text(l10n.settingsStorageLimitHint, style: hint),
            ),
            Divider(height: 1, color: colors.line),
            SwitchListTile(
              key: const ValueKey(SettingKeys.autoDownloadVideo),
              value: storage.autoDownloadVideo,
              onChanged: _setAutoDownloadVideo,
              title: Text(
                l10n.settingsStorageAutoVideo,
                style: TextStyle(color: colors.ink),
              ),
              subtitle: Text(l10n.settingsStorageAutoVideoHint, style: hint),
            ),
          ],
        ),
        const SizedBox(height: 16),
        _Card(
          children: [
            _SizeRow(
              label: l10n.settingsStorageDatabase,
              bytes: usage.dbBytes,
              hint: l10n.settingsStorageDatabaseHint,
            ),
            Divider(height: 1, color: colors.line),
            _SizeRow(
              label: l10n.settingsStorageTotal,
              bytes: usage.mediaBytes + usage.dbBytes,
            ),
          ],
        ),
        const SizedBox(height: 20),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: OutlinedButton.icon(
            key: StorageSection.clearKey,
            onPressed: _busy || usage.mediaFiles == 0 ? null : _clear,
            icon: const Icon(Icons.delete_outline, size: 18),
            label: Text(l10n.settingsStorageClear),
            style: OutlinedButton.styleFrom(
              foregroundColor: colors.crit,
              side: BorderSide(color: colors.line2),
            ),
          ),
        ),
        if (cleared != null)
          Padding(
            key: StorageSection.resultKey,
            padding: const EdgeInsetsDirectional.fromSTEB(4, 12, 4, 0),
            child: Text(
              [
                l10n.settingsStorageCleared(
                  context.byteSize(cleared.freedBytes),
                ),
                if (cleared.skippedFiles > 0)
                  l10n.settingsStorageSkipped(cleared.skippedFiles),
              ].join(' '),
              style: text.bodyMedium?.copyWith(
                color: cleared.skippedFiles > 0 ? colors.warn : colors.ink2,
              ),
            ),
          ),
      ],
    );
  }
}

/// Asks before the cache is cleared (R6): what it deletes, and that
/// messages stay. True when the user said clear.
Future<bool> _confirmClear(BuildContext context) async {
  final l10n = context.l10n;
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text(l10n.settingsStorageClearTitle),
      content: Text(l10n.settingsStorageClearBody),
      actions: [
        TextButton(
          key: StorageSection.cancelKey,
          onPressed: () => Navigator.of(context).pop(false),
          child: Text(l10n.settingsStorageClearCancel),
        ),
        FilledButton(
          key: StorageSection.confirmKey,
          onPressed: () => Navigator.of(context).pop(true),
          child: Text(l10n.settingsStorageClearConfirm),
        ),
      ],
    ),
  );
  return confirmed ?? false;
}

/// A card of the section, as the other sections have.
class _Card extends StatelessWidget {
  const _Card({required this.children});

  final List<Widget> children;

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
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: children,
      ),
    );
  }
}

/// The media cache against its limit (R2): "1.2 GB of 2 GB", a bar, and
/// how many files. While [busy], the bar moves on its own.
class _CacheUsage extends StatelessWidget {
  const _CacheUsage({required this.usage, required this.busy});

  final StorageUsageDto usage;

  final bool busy;

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final used = context.byteSize(usage.mediaBytes);
    final limit = context.byteSize(usage.capBytes);
    final full = usage.capBytes <= 0
        ? 1.0
        : (usage.mediaBytes / usage.capBytes).clamp(0.0, 1.0);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                l10n.settingsStorageMediaCache,
                style: text.titleSmall?.copyWith(color: colors.ink),
              ),
            ),
            Text(
              l10n.settingsStorageUsage(used, limit),
              style: text.bodyMedium?.copyWith(color: colors.ink),
            ),
          ],
        ),
        const SizedBox(height: 10),
        Semantics(
          label: l10n.settingsStorageUsageLabel(used, limit),
          excludeSemantics: true,
          child: LinearProgressIndicator(
            key: StorageSection.barKey,
            value: busy ? null : full,
            minHeight: 8,
            borderRadius: const BorderRadius.all(Radius.circular(4)),
            color: colors.accent,
            backgroundColor: colors.surface2,
          ),
        ),
        const SizedBox(height: 8),
        Text(
          l10n.settingsStorageFiles(usage.mediaFiles),
          style: text.bodySmall?.copyWith(color: colors.ink2),
        ),
      ],
    );
  }
}

/// The menu of the cache's limits (R3). A stored limit that isn't one of
/// them is in it too, so the menu always shows what is stored.
class _LimitPicker extends StatelessWidget {
  const _LimitPicker({required this.limit, required this.onPicked});

  final int limit;

  /// Null while the controls are off.
  final void Function(int bytes)? onPicked;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final limits = {...mediaCacheLimits, limit}.toList()..sort();
    final onPicked = this.onPicked;
    return DropdownButton<int>(
      key: const ValueKey(SettingKeys.mediaCacheMaxBytes),
      value: limit,
      underline: const SizedBox.shrink(),
      borderRadius: const BorderRadius.all(Radius.circular(8)),
      dropdownColor: colors.surface,
      style: Theme.of(context).textTheme.bodyLarge?.copyWith(color: colors.ink),
      onChanged: onPicked == null
          ? null
          : (picked) {
              if (picked != null && picked != limit) onPicked(picked);
            },
      items: [
        for (final bytes in limits)
          DropdownMenuItem(value: bytes, child: Text(context.byteSize(bytes))),
      ],
    );
  }
}

/// A size with its label, and a line under it when there is a [hint].
class _SizeRow extends StatelessWidget {
  const _SizeRow({required this.label, required this.bytes, this.hint});

  final String label;

  final int bytes;

  final String? hint;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final hint = this.hint;
    return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(16, 14, 16, 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  label,
                  style: text.bodyLarge?.copyWith(color: colors.ink),
                ),
              ),
              Text(
                context.byteSize(bytes),
                style: text.bodyLarge?.copyWith(color: colors.ink),
              ),
            ],
          ),
          if (hint != null) ...[
            const SizedBox(height: 4),
            Text(hint, style: text.bodySmall?.copyWith(color: colors.ink2)),
          ],
        ],
      ),
    );
  }
}

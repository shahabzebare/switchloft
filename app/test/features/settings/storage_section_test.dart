// Settings › Storage (spec M3-13): the cache against its limit, the
// database and the total, read each time the section opens (R2); the limit
// (R3) and the usage after a lower one (R4); the video switch (R5, AC4);
// clearing after a confirmation (R6, AC5), and the files the OS wouldn't
// delete (R7).
import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/features/settings/data/settings_repository.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';
import 'package:switchloft/features/settings/ui/storage_section.dart';

import '../../support/switchloft_app.dart';

const _mib = 1024 * 1024;
const _gib = 1024 * _mib;

final _en = lookupAppLocalizations(const Locale('en'));

/// A core whose cache holds [files] files of [mediaBytes] in all, under
/// [cap], next to a database of [dbBytes].
FakeCoreApi _core({
  int mediaBytes = _gib,
  int files = 4,
  int dbBytes = 512 * _mib,
  int cap = 2 * _gib,
  Map<String, String> settings = const {},
}) => FakeCoreApi(settings: settings)
  ..storage = StorageUsageDto(
    mediaBytes: mediaBytes,
    mediaFiles: files,
    dbBytes: dbBytes,
    capBytes: cap,
  );

/// Opens Settings › Storage in the app on [core].
Future<void> _open(WidgetTester tester, FakeCoreApi core) async {
  final container = await pumpSwitchloft(tester, core: core);
  container.read(routerProvider).go(SettingsSection.storage.path);
  await tester.pumpAndSettle();
}

/// Goes to another section of Settings, then back to Storage.
Future<void> _reopen(WidgetTester tester) async {
  final router = tester.container().read(routerProvider);
  router.go(SettingsSection.appearance.path);
  await tester.pumpAndSettle();
  router.go(SettingsSection.storage.path);
  await tester.pumpAndSettle();
}

Finder get _limitPicker =>
    find.byKey(const ValueKey(SettingKeys.mediaCacheMaxBytes));

Finder get _videoSwitch =>
    find.byKey(const ValueKey(SettingKeys.autoDownloadVideo));

LinearProgressIndicator _bar(WidgetTester tester) =>
    tester.widget<LinearProgressIndicator>(find.byKey(StorageSection.barKey));

bool _isOn(WidgetTester tester) =>
    tester.widget<SwitchListTile>(_videoSwitch).value;

bool _canClear(WidgetTester tester) =>
    tester.widget<OutlinedButton>(find.byKey(StorageSection.clearKey)).enabled;

/// Picks [label] in the limit's menu.
Future<void> _pickLimit(WidgetTester tester, String label) async {
  await tester.tap(_limitPicker);
  await tester.pumpAndSettle();
  await tester.tap(find.text(label).last);
  await tester.pumpAndSettle();
}

/// Taps "Clear media cache", which asks first.
Future<void> _askToClear(WidgetTester tester) async {
  await tester.tap(find.byKey(StorageSection.clearKey));
  await tester.pumpAndSettle();
}

void main() {
  group('the usage (R2)', () {
    testWidgets('it shows the cache against its limit as text and a bar, its '
        'files, the database and the total', (tester) async {
      await _open(tester, _core());

      expect(find.text(_en.settingsStorageMediaCache), findsOneWidget);
      expect(find.text(_en.settingsStorageUsage('1 GB', '2 GB')), findsOne);
      expect(_bar(tester).value, 0.5);
      expect(
        find.bySemanticsLabel(_en.settingsStorageUsageLabel('1 GB', '2 GB')),
        findsOneWidget,
      );
      expect(find.text(_en.settingsStorageFiles(4)), findsOneWidget);
      expect(find.text(_en.settingsStorageDatabase), findsOneWidget);
      expect(find.text('512 MB'), findsOneWidget);
      expect(find.text(_en.settingsStorageTotal), findsOneWidget);
      expect(find.text('1.5 GB'), findsOneWidget);
      expect(find.text(_en.settingsComingLater), findsNothing);
    });

    testWidgets('it reads the usage again each time the section opens', (
      tester,
    ) async {
      final core = _core();
      await _open(tester, core);
      expect(core.storageUsageCalls, 1);

      core.storage = const StorageUsageDto(
        mediaBytes: 300 * _mib,
        mediaFiles: 2,
        dbBytes: 512 * _mib,
        capBytes: 2 * _gib,
      );
      await _reopen(tester);

      expect(core.storageUsageCalls, 2);
      expect(find.text(_en.settingsStorageUsage('300 MB', '2 GB')), findsOne);
      expect(find.text(_en.settingsStorageFiles(2)), findsOneWidget);
    });

    testWidgets("when it can't be read, it says so, and Try again reads it", (
      tester,
    ) async {
      final core = _core();
      final container = await pumpSwitchloft(tester, core: core);
      core.nextError = const BridgeError(code: ErrorCode.store, message: 'x');
      container.read(routerProvider).go(SettingsSection.storage.path);
      await tester.pumpAndSettle();
      expect(find.text(_en.settingsStorageLoadFailed), findsOneWidget);

      await tester.tap(find.text(_en.settingsStorageRetry));
      await tester.pumpAndSettle();

      expect(find.text(_en.settingsStorageLoadFailed), findsNothing);
      expect(find.text(_en.settingsStorageUsage('1 GB', '2 GB')), findsOne);
    });
  });

  group('the limit (R3, R4, AC4)', () {
    testWidgets('the menu has the five limits, and shows the stored one', (
      tester,
    ) async {
      await _open(tester, _core(cap: 5 * _gib));
      expect(
        find.descendant(of: _limitPicker, matching: find.text('5 GB')),
        findsOneWidget,
      );

      await tester.tap(_limitPicker);
      await tester.pumpAndSettle();

      for (final label in ['512 MB', '1 GB', '2 GB', '5 GB', '10 GB']) {
        expect(find.text(label), findsWidgets, reason: label);
      }
    });

    testWidgets('the limit picked is stored as bytes', (tester) async {
      final core = _core();
      await _open(tester, core);

      await _pickLimit(tester, '10 GB');

      expect(core.settings[SettingKeys.mediaCacheMaxBytes], '${10 * _gib}');
      expect(find.text(_en.settingsStorageUsage('1 GB', '10 GB')), findsOne);
    });

    testWidgets('below the usage, the section shows the usage after the core '
        'evicted', (tester) async {
      final core = _core();
      await _open(tester, core);
      final reads = core.storageUsageCalls;

      await _pickLimit(tester, '512 MB');

      expect(core.settings[SettingKeys.mediaCacheMaxBytes], '${512 * _mib}');
      expect(core.storageUsageCalls, reads + 1);
      expect(find.text(_en.settingsStorageUsage('512 MB', '512 MB')), findsOne);
      expect(find.text(_en.settingsStorageFiles(2)), findsOneWidget);
      expect(_bar(tester).value, 1.0);
    });

    testWidgets("a limit that can't be stored says so, and the stored one "
        'shows again', (tester) async {
      final core = _core();
      await _open(tester, core);
      core.nextError = const BridgeError(code: ErrorCode.store, message: 'x');

      await _pickLimit(tester, '10 GB');

      expect(find.text(_en.settingsStorageSaveFailed), findsOneWidget);
      expect(core.settings[SettingKeys.mediaCacheMaxBytes], isNull);
      expect(find.text(_en.settingsStorageUsage('1 GB', '2 GB')), findsOne);
    });
  });

  group('the video switch (R5, AC4)', () {
    testWidgets('it is off when nothing is stored', (tester) async {
      await _open(tester, _core());
      expect(find.text(_en.settingsStorageAutoVideo), findsOneWidget);
      expect(_isOn(tester), isFalse);
    });

    testWidgets('it shows what is stored, and stores each turn', (
      tester,
    ) async {
      final core = _core(settings: {SettingKeys.autoDownloadVideo: 'true'});
      await _open(tester, core);
      expect(_isOn(tester), isTrue);

      await tester.tap(_videoSwitch);
      await tester.pumpAndSettle();
      expect(_isOn(tester), isFalse);
      expect(core.settings[SettingKeys.autoDownloadVideo], 'false');

      await tester.tap(_videoSwitch);
      await tester.pumpAndSettle();
      expect(_isOn(tester), isTrue);
      expect(core.settings[SettingKeys.autoDownloadVideo], 'true');
    });

    testWidgets("a turn that can't be stored goes back and says so", (
      tester,
    ) async {
      final core = _core();
      await _open(tester, core);
      core.nextError = const BridgeError(code: ErrorCode.store, message: 'x');

      await tester.tap(_videoSwitch);
      await tester.pumpAndSettle();

      expect(_isOn(tester), isFalse);
      expect(core.settings[SettingKeys.autoDownloadVideo], isNull);
      expect(find.text(_en.settingsStorageSaveFailed), findsOneWidget);
    });
  });

  group('clearing (R6, R7, AC5)', () {
    testWidgets('it asks first, with what goes and what stays', (tester) async {
      await _open(tester, _core());

      await _askToClear(tester);

      expect(find.text(_en.settingsStorageClearTitle), findsOneWidget);
      expect(find.text(_en.settingsStorageClearBody), findsOneWidget);
      expect(find.byKey(StorageSection.confirmKey), findsOneWidget);
      expect(find.byKey(StorageSection.cancelKey), findsOneWidget);
    });

    testWidgets('AC5: cancelling the confirmation calls nothing', (
      tester,
    ) async {
      final core = _core();
      await _open(tester, core);
      final reads = core.storageUsageCalls;

      await _askToClear(tester);
      await tester.tap(find.byKey(StorageSection.cancelKey));
      await tester.pumpAndSettle();

      expect(find.text(_en.settingsStorageClearTitle), findsNothing);
      expect(core.clearMediaCacheCalls, 0);
      expect(core.storageUsageCalls, reads);
      expect(find.byKey(StorageSection.resultKey), findsNothing);
      expect(find.text(_en.settingsStorageUsage('1 GB', '2 GB')), findsOne);
    });

    testWidgets('Clear clears, says what it freed, and shows the usage after', (
      tester,
    ) async {
      final core = _core();
      await _open(tester, core);

      await _askToClear(tester);
      await tester.tap(find.byKey(StorageSection.confirmKey));
      await tester.pumpAndSettle();

      expect(core.clearMediaCacheCalls, 1);
      expect(find.text(_en.settingsStorageCleared('1 GB')), findsOneWidget);
      expect(find.text(_en.settingsStorageUsage('0 B', '2 GB')), findsOne);
      expect(find.text(_en.settingsStorageFiles(0)), findsOneWidget);
      expect(find.text('512 MB'), findsNWidgets(2), reason: 'db and total');
      expect(_canClear(tester), isFalse, reason: 'nothing left to clear');
    });

    testWidgets("R7: files the OS wouldn't delete are counted, and the "
        'section says so', (tester) async {
      final core = _core()
        ..skippedFiles = 1
        ..skippedFileBytes = 10 * _mib;
      await _open(tester, core);

      await _askToClear(tester);
      await tester.tap(find.byKey(StorageSection.confirmKey));
      await tester.pumpAndSettle();

      final said = tester.widget<Text>(
        find.descendant(
          of: find.byKey(StorageSection.resultKey),
          matching: find.byType(Text),
        ),
      );
      expect(
        said.data,
        '${_en.settingsStorageCleared('1,014 MB')} '
        '${_en.settingsStorageSkipped(1)}',
      );
      expect(find.text(_en.settingsStorageUsage('10 MB', '2 GB')), findsOne);
      expect(find.text(_en.settingsStorageFiles(1)), findsOneWidget);
      expect(_canClear(tester), isTrue, reason: 'it can be tried again');
    });

    testWidgets('while it clears, the controls are off and the bar moves', (
      tester,
    ) async {
      final hold = Completer<void>();
      final core = _core()..holdClear = hold;
      await _open(tester, core);

      await _askToClear(tester);
      await tester.tap(find.byKey(StorageSection.confirmKey));
      await tester.pump();
      await tester.pump();

      expect(_bar(tester).value, isNull);
      expect(_canClear(tester), isFalse);
      expect(
        tester.widget<DropdownButton<int>>(_limitPicker).onChanged,
        isNull,
      );

      hold.complete();
      await tester.pumpAndSettle();
      expect(_bar(tester).value, 0.0);
      expect(
        tester.widget<DropdownButton<int>>(_limitPicker).onChanged,
        isNotNull,
      );
    });

    testWidgets('a clear that fails says so, and reads the usage again', (
      tester,
    ) async {
      final core = _core();
      await _open(tester, core);
      final reads = core.storageUsageCalls;
      core.nextError = const BridgeError(code: ErrorCode.store, message: 'x');

      await _askToClear(tester);
      await tester.tap(find.byKey(StorageSection.confirmKey));
      await tester.pumpAndSettle();

      expect(find.text(_en.settingsStorageClearFailed), findsOneWidget);
      expect(core.storageUsageCalls, reads + 1);
      expect(find.byKey(StorageSection.resultKey), findsNothing);
    });
  });
}

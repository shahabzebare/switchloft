// Settings › About › Diagnostics (spec M5-05): the link from About (R1), the
// report's preview with every section (R1, R2, R6, AC4), Copy report (R6,
// AC4), Save as file (R6), the names switch (R5), Open logs folder (R7,
// AC5) and the updates from the core's events, with no polling (R8).
import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/links.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/settings/data/diagnostics_facts.dart';
import 'package:switchloft/features/settings/data/report_saver.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/ui/diagnostics_page.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

final _en = lookupAppLocalizations(const Locale('en'));

const _facts = PlatformFacts(
  flutterVersion: '3.50.1',
  dartVersion: '3.14.0',
  os: 'linux',
  osVersion: 'Linux 6.8.0-45-generic #45-Ubuntu SMP',
  cpuArch: 'x64',
);

const _info = AppInfo(
  appVersion: '0.3.0',
  coreVersion: '0.3.0',
  schemaVersion: 14,
);

/// A core with one server and one working session.
FakeCoreApi _core() => FakeCoreApi(
  appInfo: _info,
  servers: [fakeServer(id: 's1', name: 'Office')],
  sessions: [
    fakeSession(
      serverId: 's1',
      name: 'sales',
      status: const SessionStatusDto.working(),
    ),
  ],
);

/// Every saved report: the name it was offered, its type's label and its
/// text.
typedef _Saved = List<({String suggestedName, String typeLabel, String text})>;

/// The app on [core], with fixed facts, links to [opened], reports saved
/// to [saved] when it is given, and the clipboard's text in [clipboard].
Future<ProviderContainer> _app(
  WidgetTester tester,
  FakeCoreApi core, {
  List<Uri>? opened,
  _Saved? saved,
  List<String>? clipboard,
}) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
    SystemChannels.platform,
    (call) async {
      if (call.method == 'Clipboard.setData') {
        final data = call.arguments as Map<Object?, Object?>;
        clipboard?.add(data['text']! as String);
      }
      return null;
    },
  );
  addTearDown(
    () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      null,
    ),
  );
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        coreStartErrorProvider.overrideWithValue(null),
        appInfoProvider.overrideWithValue(_info),
        platformFactsProvider.overrideWithValue(_facts),
        linkOpenerProvider.overrideWithValue((uri) async {
          opened?.add(uri);
          return true;
        }),
        reportSaverProvider.overrideWithValue(
          saved == null
              ? null
              : ({
                  required suggestedName,
                  required typeLabel,
                  required text,
                }) async {
                  saved.add((
                    suggestedName: suggestedName,
                    typeLabel: typeLabel,
                    text: text,
                  ));
                  return '/home/user/$suggestedName';
                },
        ),
      ],
      child: const SwitchloftApp(),
    ),
  );
  await tester.pump();
  return tester.container();
}

/// Opens the Diagnostics page straight away.
Future<void> _openPage(WidgetTester tester) async {
  tester.container().read(routerProvider).go(DiagnosticsPage.path);
  await tester.pumpAndSettle();
}

/// The preview's text.
String _preview(WidgetTester tester) {
  final preview = tester.widget<SelectableText>(
    find.descendant(
      of: find.byKey(DiagnosticsPage.previewKey),
      matching: find.byType(SelectableText),
    ),
  );
  return preview.data!;
}

bool _isEnabled(WidgetTester tester, Key key) =>
    tester.widget<ButtonStyleButton>(find.byKey(key)).enabled;

void main() {
  testWidgets('About links to Diagnostics (R1)', (tester) async {
    await _app(tester, _core());
    tester.container().read(routerProvider).go(SettingsSection.about.path);
    await tester.pumpAndSettle();

    await tester.tap(find.text(_en.settingsAboutDiagnostics));
    await tester.pumpAndSettle();
    final router = tester.container().read(routerProvider);
    expect(router.state.uri.path, DiagnosticsPage.path);
    expect(find.byKey(DiagnosticsPage.previewKey), findsOneWidget);

    await tester.tap(find.byKey(DiagnosticsPage.backKey));
    await tester.pumpAndSettle();
    expect(router.state.uri.path, SettingsSection.about.path);
  });

  testWidgets('the preview is the core\'s report, with every section, and '
      'Copy report puts exactly it on the clipboard (R1, R2, R6, AC4)', (
    tester,
  ) async {
    final core = _core();
    final clipboard = <String>[];
    await _app(tester, core, clipboard: clipboard);
    await _openPage(tester);

    expect(core.diagnosticsCalls, hasLength(1));
    final asked = core.diagnosticsCalls.single;
    expect(asked.includeNames, isFalse);
    expect(
      asked.app,
      const DiagnosticsAppDto(
        flutterVersion: '3.50.1',
        dartVersion: '3.14.0',
        os: 'linux',
        osVersion: 'Linux 6.8.0-45-generic #45-Ubuntu SMP',
        cpuArch: 'x64',
        uiLanguage: 'en',
        uiDirection: 'ltr',
      ),
    );
    final report = await core.diagnosticsReport(
      includeNames: false,
      app: asked.app,
    );
    final shown = _preview(tester);
    expect(shown, report);
    for (final section in [
      '== Versions ==',
      '== Environment ==',
      '== Servers (1) ==',
      '== Sessions (1) ==',
      '== Recent errors',
    ]) {
      expect(shown, contains(section));
    }
    expect(shown, contains('UI direction: ltr'));
    expect(shown, contains('server-1'));
    expect(shown, isNot(contains('Office')));

    await tester.tap(find.byKey(DiagnosticsPage.copyKey));
    await tester.pumpAndSettle();
    expect(clipboard, [shown]);
    expect(find.text(_en.diagnosticsCopied), findsOneWidget);
  });

  testWidgets('in Arabic the core hears rtl, and the preview stays left to '
      'right (R1)', (tester) async {
    final core = _core();
    await _app(tester, core);
    tester.container().read(localeProvider.notifier).set(AppLanguage.ar);
    await _openPage(tester);

    final app = core.diagnosticsCalls.last.app;
    expect((app.uiLanguage, app.uiDirection), ('ar', 'rtl'));
    final preview = tester.widget<SelectableText>(
      find.descendant(
        of: find.byKey(DiagnosticsPage.previewKey),
        matching: find.byType(SelectableText),
      ),
    );
    expect(preview.textDirection, TextDirection.ltr);
  });

  testWidgets('the names switch asks for the report with the names (R5)', (
    tester,
  ) async {
    final core = _core();
    await _app(tester, core);
    await _openPage(tester);
    expect(_preview(tester), isNot(contains('"Office"')));

    await tester.tap(find.byKey(DiagnosticsPage.namesKey));
    await tester.pumpAndSettle();
    expect(core.diagnosticsCalls.last.includeNames, isTrue);
    expect(_preview(tester), contains('server-1 "Office"'));
    expect(_preview(tester), contains('session-1 "sales" on server-1'));
  });

  testWidgets('a server that changes and a session status rebuild the '
      'report, and nothing asks on a timer (R8)', (tester) async {
    final core = _core();
    await _app(tester, core);
    await _openPage(tester);
    final calls = core.diagnosticsCalls.length;

    // No polling: a long wait asks nothing.
    await tester.pump(const Duration(minutes: 5));
    expect(core.diagnosticsCalls, hasLength(calls));

    core.servers.add(fakeServer(id: 's2', name: 'Home'));
    core.push([UiEvent.serverChanged(core.servers.last)]);
    await tester.pumpAndSettle();
    expect(core.diagnosticsCalls, hasLength(calls + 1));
    expect(_preview(tester), contains('== Servers (2) =='));

    core.sessions[0] = fakeSession(
      serverId: 's1',
      name: 'sales',
      status: const SessionStatusDto.failed(),
    );
    core.push([
      const UiEvent.sessionStatus(
        session: SessionRef(serverId: 's1', name: 'sales'),
        status: SessionStatusDto.failed(),
        statusData: StatusDataDto.none(),
      ),
    ]);
    await tester.pumpAndSettle();
    expect(core.diagnosticsCalls, hasLength(calls + 2));
    expect(_preview(tester), contains('Status: FAILED'));
  });

  testWidgets('Open logs folder opens the core\'s logs folder as a file URI '
      '(R7, AC5)', (tester) async {
    final core = _core()..logsDirectory = '/home/user/.local/state/logs';
    final opened = <Uri>[];
    await _app(tester, core, opened: opened);
    await _openPage(tester);

    await tester.tap(find.byKey(DiagnosticsPage.logsKey));
    await tester.pumpAndSettle();
    expect(opened, [Uri.parse('file:///home/user/.local/state/logs/')]);
  });

  testWidgets('Save as file offers switchloft-diagnostics.txt with the '
      'preview\'s text (R6)', (tester) async {
    final _Saved saved = [];
    await _app(tester, _core(), saved: saved);
    await _openPage(tester);

    expect(_isEnabled(tester, DiagnosticsPage.saveKey), isTrue);
    await tester.tap(find.byKey(DiagnosticsPage.saveKey));
    await tester.pumpAndSettle();
    expect(saved, [
      (
        suggestedName: 'switchloft-diagnostics.txt',
        typeLabel: _en.diagnosticsFileTypeText,
        text: _preview(tester),
      ),
    ]);
    expect(find.text(_en.diagnosticsSaved), findsOneWidget);
  });

  testWidgets('in Arabic, the save dialog names the file type in Arabic '
      '(R6)', (tester) async {
    final _Saved saved = [];
    await _app(tester, _core(), saved: saved);
    tester.container().read(localeProvider.notifier).set(AppLanguage.ar);
    await _openPage(tester);

    await tester.tap(find.byKey(DiagnosticsPage.saveKey));
    await tester.pumpAndSettle();
    final ar = lookupAppLocalizations(const Locale('ar'));
    expect(ar.diagnosticsFileTypeText, isNot(_en.diagnosticsFileTypeText));
    expect(saved.single.typeLabel, ar.diagnosticsFileTypeText);
  });

  testWidgets('while the report with other names comes, the old one can '
      'be neither copied nor saved (R5, R6)', (tester) async {
    final core = _core();
    final clipboard = <String>[];
    final _Saved saved = [];
    await _app(tester, core, clipboard: clipboard, saved: saved);
    await _openPage(tester);
    await tester.tap(find.byKey(DiagnosticsPage.namesKey));
    await tester.pumpAndSettle();
    final named = _preview(tester);
    expect(named, contains('"Office"'));

    // Names off: the next report waits.
    final hold = core.holdDiagnostics = Completer<void>();
    await tester.tap(find.byKey(DiagnosticsPage.namesKey));
    await tester.pump();
    expect(core.diagnosticsCalls.last.includeNames, isFalse);
    expect(_isEnabled(tester, DiagnosticsPage.copyKey), isFalse);
    expect(_isEnabled(tester, DiagnosticsPage.saveKey), isFalse);
    await tester.tap(find.byKey(DiagnosticsPage.copyKey));
    await tester.tap(find.byKey(DiagnosticsPage.saveKey));
    await tester.pump();
    expect(clipboard, isEmpty);
    expect(saved, isEmpty);
    expect(
      find.descendant(
        of: find.byKey(DiagnosticsPage.previewKey),
        matching: find.byType(SelectableText),
      ),
      findsNothing,
      reason: 'the old report is not selectable either',
    );

    hold.complete();
    await tester.pumpAndSettle();
    expect(_preview(tester), isNot(contains('"Office"')));
    await tester.tap(find.byKey(DiagnosticsPage.copyKey));
    await tester.pumpAndSettle();
    expect(clipboard, [_preview(tester)]);
  });

  testWidgets('when the report with other names fails, the page says so, '
      'and the old one is gone (R5, R6)', (tester) async {
    final core = _core();
    final clipboard = <String>[];
    await _app(tester, core, clipboard: clipboard);
    await _openPage(tester);
    await tester.tap(find.byKey(DiagnosticsPage.namesKey));
    await tester.pumpAndSettle();
    expect(_preview(tester), contains('"Office"'));

    core.nextDiagnosticsError = const BridgeError(
      code: ErrorCode.store,
      message: 'the database failed',
    );
    await tester.tap(find.byKey(DiagnosticsPage.namesKey));
    await tester.pumpAndSettle();
    expect(find.text(_en.diagnosticsLoadFailed), findsOneWidget);
    expect(find.byKey(DiagnosticsPage.previewKey), findsNothing);
    expect(_isEnabled(tester, DiagnosticsPage.copyKey), isFalse);
    expect(_isEnabled(tester, DiagnosticsPage.saveKey), isFalse);
    await tester.tap(find.byKey(DiagnosticsPage.copyKey));
    await tester.pump();
    expect(clipboard, isEmpty);
  });

  testWidgets('without a way to save a file, Save as file is off (R6)', (
    tester,
  ) async {
    await _app(tester, _core());
    await _openPage(tester);
    expect(_isEnabled(tester, DiagnosticsPage.saveKey), isFalse);
    expect(_isEnabled(tester, DiagnosticsPage.copyKey), isTrue);
  });

  testWidgets('a report that can\'t be built says so, and Try again asks '
      'again', (tester) async {
    final core = _core()
      ..nextDiagnosticsError = const BridgeError(
        code: ErrorCode.store,
        message: 'the database failed',
      );
    await _app(tester, core);
    await _openPage(tester);
    expect(find.text(_en.diagnosticsLoadFailed), findsOneWidget);
    expect(_isEnabled(tester, DiagnosticsPage.copyKey), isFalse);

    await tester.tap(find.text(_en.diagnosticsRetry));
    await tester.pumpAndSettle();
    expect(find.byKey(DiagnosticsPage.previewKey), findsOneWidget);
    expect(_preview(tester), contains('== Versions =='));
  });
}

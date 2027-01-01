// What the server screens read from a server and a session (spec M1-20, R1,
// R2 and R6): the http warning's rule, the host, the tier's cut-off, the
// phone number, the probe's rows and request ids.
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/features/servers/data/server_info.dart';
import 'package:switchloft/features/servers/state/probe_rows.dart';

void main() {
  group('isInsecureHttpUrl (R6)', () {
    test('plain http to another host warns', () {
      for (final url in [
        'http://10.0.0.5',
        'http://192.168.1.20:3000',
        'http://waha.example.com/waha',
        'HTTP://waha.example.com',
        '  http://waha.example.com  ',
        // Only the whole name is this computer, as in the core.
        'http://localhost.example.com',
        'http://127.0.0.2:3000',
      ]) {
        expect(isInsecureHttpUrl(url), isTrue, reason: url);
      }
    });

    test('this computer, https and a URL without a scheme do not warn', () {
      for (final url in [
        'http://localhost:3000',
        'http://LOCALHOST:3000',
        'http://127.0.0.1:3000',
        'http://[::1]:3000',
        'https://waha.example.com',
        'https://10.0.0.5',
        // The core makes it https.
        'waha.example.com',
        'localhost:3000',
        '',
        'http://',
      ]) {
        expect(isInsecureHttpUrl(url), isFalse, reason: url);
      }
    });
  });

  test('displayHost is the host, with its port when it has one (R1)', () {
    expect(displayHost('https://waha.example.com'), 'waha.example.com');
    expect(displayHost('https://waha.example.com/waha'), 'waha.example.com');
    expect(displayHost('http://localhost:3000'), 'localhost:3000');
    expect(displayHost('http://[::1]:3000'), '[::1]:3000');
    expect(displayHost('not a url'), 'not a url');
  });

  test('the tier shows only for a version older than 2026.6.1 (R1)', () {
    for (final version in ['2026.5.9', '2025.12.1', '2024.9.1', '2026.6.0']) {
      expect(showsTier(version), isTrue, reason: version);
    }
    for (final version in [
      '2026.6.1',
      '2026.6.2',
      '2026.10.1',
      '2027.1.1',
      null,
      'latest',
    ]) {
      expect(showsTier(version), isFalse, reason: version);
    }
  });

  test('engine and tier names stay as WAHA spells them', () {
    expect(engineName(EngineDto.gows), 'GOWS');
    expect(engineName(EngineDto.noweb), 'NOWEB');
    expect(engineName(EngineDto.webjs), 'WEBJS');
    expect(engineName(EngineDto.wpp), 'WPP');
    expect(engineName(EngineDto.unknown), isNull);
    expect(tierName(TierDto.plus), 'Plus');
    expect(tierName(TierDto.core), 'Core');
    expect(tierName(TierDto.unknown), isNull);
  });

  test('phoneNumberOf reads the number of a c.us id (R2)', () {
    expect(phoneNumberOf('11111111111@c.us'), '+11111111111');
    expect(phoneNumberOf('123123@lid'), isNull);
    expect(phoneNumberOf(null), isNull);
    expect(phoneNumberOf('abc@c.us'), isNull);
  });

  test('newRequestId makes a new id each time (R3)', () {
    final ids = {for (var i = 0; i < 100; i++) newRequestId()};
    expect(ids, hasLength(100));
    expect(ids.first, matches(RegExp(r'^[0-9a-f]{32}$')));
  });

  group('probeRowStates (R4)', () {
    Map<ProbeRow, ProbeRowState> rows(ProbeStepDto step, ProbeStateDto state) =>
        probeRowStates(step, state);
    const p = ProbeRowState.pending;
    const r = ProbeRowState.running;
    const d = ProbeRowState.done;
    const f = ProbeRowState.failed;

    test('before any step, every row waits', () {
      expect(probeRowStates(null, null).values, everyElement(p));
      expect(probeRowStates(null, null).keys, ProbeRow.values);
    });

    test("the core's six steps fill the five rows", () {
      expect(rows(ProbeStepDto.normalize, ProbeStateDto.running).values, [
        r,
        p,
        p,
        p,
        p,
      ]);
      // Reaching the server is the URL check, then the ping.
      expect(rows(ProbeStepDto.normalize, ProbeStateDto.done).values, [
        r,
        p,
        p,
        p,
        p,
      ]);
      expect(rows(ProbeStepDto.ping, ProbeStateDto.done).values, [
        d,
        p,
        p,
        p,
        p,
      ]);
      expect(rows(ProbeStepDto.version, ProbeStateDto.running).values, [
        d,
        r,
        p,
        p,
        p,
      ]);
      expect(rows(ProbeStepDto.sessions, ProbeStateDto.done).values, [
        d,
        d,
        d,
        p,
        p,
      ]);
      expect(rows(ProbeStepDto.saveKey, ProbeStateDto.running).values, [
        d,
        d,
        d,
        r,
        p,
      ]);
      expect(rows(ProbeStepDto.connect, ProbeStateDto.done).values, [
        d,
        d,
        d,
        d,
        d,
      ]);
    });

    test('a failed step fails its row; the rows after it wait', () {
      expect(rows(ProbeStepDto.normalize, ProbeStateDto.failed).values, [
        f,
        p,
        p,
        p,
        p,
      ]);
      expect(rows(ProbeStepDto.version, ProbeStateDto.failed).values, [
        d,
        f,
        p,
        p,
        p,
      ]);
      expect(rows(ProbeStepDto.connect, ProbeStateDto.failed).values, [
        d,
        d,
        d,
        d,
        f,
      ]);
    });
  });
}

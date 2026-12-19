import 'dart:math';

import '../../../core/bridge/core_api.dart';

// What the server screens read from a server and a session (spec M1-20).
// The core decides everything about a server; these only say how to show
// what it said, and what to warn about while a URL is typed.

/// The names that stay on this computer, as the core has them
/// (`switchloft-core` servers/url.rs, `LOOPBACK_HOSTS`). `Uri.host` drops
/// the brackets of an IPv6 address.
const _loopbackHosts = {'localhost', '127.0.0.1', '::1'};

/// Whether [typed] is plain `http://` to a host other than this computer, so
/// the key and messages would cross the network unencrypted (R6).
///
/// The same rule as the core's `insecure_http`: only an `http` scheme that
/// was typed counts, because the core makes a URL without a scheme `https`
/// unless it is this computer.
bool isInsecureHttpUrl(String typed) {
  final text = typed.trim();
  if (!text.toLowerCase().startsWith('http://')) return false;
  final host = Uri.tryParse(text)?.host.toLowerCase() ?? '';
  return host.isNotEmpty && !_loopbackHosts.contains(host);
}

/// The host of a stored base URL, with its port when it has one, for a
/// server's card (R1). Anything that isn't a URL comes back as it is.
String displayHost(String baseUrl) {
  final uri = Uri.tryParse(baseUrl);
  if (uri == null || uri.host.isEmpty) return baseUrl;
  final host = uri.host.contains(':') ? '[${uri.host}]' : uri.host;
  return uri.hasPort ? '$host:${uri.port}' : host;
}

/// The first WAHA version without separate tiers: Plus merged into Core
/// (research sessions-auth-dashboard.md §7.4).
const _tiersMerged = [2026, 6, 1];

/// Whether a server's card shows its tier: only when its [version] is known
/// and older than 2026.6.1 (R1; research §11.1).
bool showsTier(String? version) {
  final match = RegExp(r'^(\d+)\.(\d+)(?:\.(\d+))?')
      .firstMatch(version?.trim() ?? '');
  if (match == null) return false;
  for (var i = 0; i < _tiersMerged.length; i++) {
    final part = int.parse(match.group(i + 1) ?? '0');
    if (part != _tiersMerged[i]) return part < _tiersMerged[i];
  }
  return false;
}

/// The engine's name as WAHA spells it, or null when it isn't known. A
/// product name: never translated.
String? engineName(EngineDto engine) => switch (engine) {
  EngineDto.webjs => 'WEBJS',
  EngineDto.wpp => 'WPP',
  EngineDto.noweb => 'NOWEB',
  EngineDto.gows => 'GOWS',
  EngineDto.unknown => null,
};

/// The tier's name, WAHA Core or WAHA Plus without "WAHA", or null when it
/// isn't known. A product name: never translated.
String? tierName(TierDto tier) => switch (tier) {
  TierDto.core => 'Core',
  TierDto.plus => 'Plus',
  TierDto.unknown => null,
};

/// The phone number of an account's WhatsApp id, such as `+11111111111` for
/// `11111111111@c.us` (research §4.1), or null when the id has none.
String? phoneNumberOf(String? meId) {
  final match = RegExp(r'^(\d+)@c\.us$').firstMatch(meId ?? '');
  return match == null ? null : '+${match.group(1)}';
}

final Random _random = Random.secure();

/// A new id for an `add_server` call: 128 random bits, in hex. The call's
/// `ProbeProgress` events carry it (R3).
String newRequestId() =>
    [for (var i = 0; i < 16; i++) _random.nextInt(256).toRadixString(16)]
        .map((byte) => byte.padLeft(2, '0'))
        .join();

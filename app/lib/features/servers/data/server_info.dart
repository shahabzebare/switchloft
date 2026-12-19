import '../../../core/bridge/core_api.dart';

/// Stub (red): spec M1-20, R6.
bool isInsecureHttpUrl(String typed) => false;

/// Stub (red): spec M1-20, R1.
String displayHost(String baseUrl) => baseUrl;

/// Stub (red): spec M1-20, R1.
bool showsTier(String? version) => false;

/// Stub (red).
String? engineName(EngineDto engine) => null;

/// Stub (red).
String? tierName(TierDto tier) => null;

/// Stub (red): spec M1-20, R2.
String? phoneNumberOf(String? meId) => null;

/// Stub (red): spec M1-20, R3.
String newRequestId() => '';

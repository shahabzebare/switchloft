// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'report_saver.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// How this build saves a report as a file: the system's save dialog
/// through `file_selector` (plan §5.1), as plain UTF-8 text. Tests put
/// another one in.

@ProviderFor(reportSaver)
final reportSaverProvider = ReportSaverProvider._();

/// How this build saves a report as a file: the system's save dialog
/// through `file_selector` (plan §5.1), as plain UTF-8 text. Tests put
/// another one in.

final class ReportSaverProvider
    extends $FunctionalProvider<ReportSaver?, ReportSaver?, ReportSaver?>
    with $Provider<ReportSaver?> {
  /// How this build saves a report as a file: the system's save dialog
  /// through `file_selector` (plan §5.1), as plain UTF-8 text. Tests put
  /// another one in.
  ReportSaverProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'reportSaverProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$reportSaverHash();

  @$internal
  @override
  $ProviderElement<ReportSaver?> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  ReportSaver? create(Ref ref) {
    return reportSaver(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(ReportSaver? value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<ReportSaver?>(value),
    );
  }
}

String _$reportSaverHash() => r'a7568609351831367dd23925987bd62b8ed078f1';

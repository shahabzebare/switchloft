// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'report_saver.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// How this build saves a report as a file, or null when it can't.
///
/// The spec saves through `file_selector` (plan §5.1), which isn't a
/// dependency yet: until it is, there is no saver, and "Save as file" is
/// off. Tests put one in.

@ProviderFor(reportSaver)
final reportSaverProvider = ReportSaverProvider._();

/// How this build saves a report as a file, or null when it can't.
///
/// The spec saves through `file_selector` (plan §5.1), which isn't a
/// dependency yet: until it is, there is no saver, and "Save as file" is
/// off. Tests put one in.

final class ReportSaverProvider
    extends $FunctionalProvider<ReportSaver?, ReportSaver?, ReportSaver?>
    with $Provider<ReportSaver?> {
  /// How this build saves a report as a file, or null when it can't.
  ///
  /// The spec saves through `file_selector` (plan §5.1), which isn't a
  /// dependency yet: until it is, there is no saver, and "Save as file" is
  /// off. Tests put one in.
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

String _$reportSaverHash() => r'5aa15d45ae8f9c71b74705403714df510f729be1';

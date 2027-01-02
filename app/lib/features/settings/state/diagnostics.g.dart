// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'diagnostics.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// Whether the report has the servers' and sessions' names (spec M5-05,
/// R5). Off each time the page opens.

@ProviderFor(DiagnosticsIncludeNames)
final diagnosticsIncludeNamesProvider = DiagnosticsIncludeNamesProvider._();

/// Whether the report has the servers' and sessions' names (spec M5-05,
/// R5). Off each time the page opens.
final class DiagnosticsIncludeNamesProvider
    extends $NotifierProvider<DiagnosticsIncludeNames, bool> {
  /// Whether the report has the servers' and sessions' names (spec M5-05,
  /// R5). Off each time the page opens.
  DiagnosticsIncludeNamesProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'diagnosticsIncludeNamesProvider',
        isAutoDispose: true,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$diagnosticsIncludeNamesHash();

  @$internal
  @override
  DiagnosticsIncludeNames create() => DiagnosticsIncludeNames();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(bool value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<bool>(value),
    );
  }
}

String _$diagnosticsIncludeNamesHash() =>
    r'0e1f78fb87bcefa4a3e529d0fe04c7ed2f024a78';

/// Whether the report has the servers' and sessions' names (spec M5-05,
/// R5). Off each time the page opens.

abstract class _$DiagnosticsIncludeNames extends $Notifier<bool> {
  bool build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<bool, bool>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<bool, bool>,
              bool,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}

/// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
/// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
/// `rtl`).
///
/// It is read from the core when the page opens, again when the names are
/// turned on or off, and again when a server changes or a session's status
/// does (R8): nothing asks on a timer, and a report that couldn't be built
/// isn't asked for again on its own: the page says so, with a button.

@ProviderFor(DiagnosticsReport)
final diagnosticsReportProvider = DiagnosticsReportFamily._();

/// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
/// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
/// `rtl`).
///
/// It is read from the core when the page opens, again when the names are
/// turned on or off, and again when a server changes or a session's status
/// does (R8): nothing asks on a timer, and a report that couldn't be built
/// isn't asked for again on its own: the page says so, with a button.
final class DiagnosticsReportProvider
    extends $AsyncNotifierProvider<DiagnosticsReport, String> {
  /// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
  /// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
  /// `rtl`).
  ///
  /// It is read from the core when the page opens, again when the names are
  /// turned on or off, and again when a server changes or a session's status
  /// does (R8): nothing asks on a timer, and a report that couldn't be built
  /// isn't asked for again on its own: the page says so, with a button.
  DiagnosticsReportProvider._({
    required DiagnosticsReportFamily super.from,
    required (String, String) super.argument,
  }) : super(
         retry: _askOnce,
         name: r'diagnosticsReportProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$diagnosticsReportHash();

  @override
  String toString() {
    return r'diagnosticsReportProvider'
        ''
        '$argument';
  }

  @$internal
  @override
  DiagnosticsReport create() => DiagnosticsReport();

  @override
  bool operator ==(Object other) {
    return other is DiagnosticsReportProvider && other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$diagnosticsReportHash() => r'3bf3f8ffbe9ed5046458569e3e00237af2045086';

/// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
/// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
/// `rtl`).
///
/// It is read from the core when the page opens, again when the names are
/// turned on or off, and again when a server changes or a session's status
/// does (R8): nothing asks on a timer, and a report that couldn't be built
/// isn't asked for again on its own: the page says so, with a button.

final class DiagnosticsReportFamily extends $Family
    with
        $ClassFamilyOverride<
          DiagnosticsReport,
          AsyncValue<String>,
          String,
          FutureOr<String>,
          (String, String)
        > {
  DiagnosticsReportFamily._()
    : super(
        retry: _askOnce,
        name: r'diagnosticsReportProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
  /// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
  /// `rtl`).
  ///
  /// It is read from the core when the page opens, again when the names are
  /// turned on or off, and again when a server changes or a session's status
  /// does (R8): nothing asks on a timer, and a report that couldn't be built
  /// isn't asked for again on its own: the page says so, with a button.

  DiagnosticsReportProvider call(String uiLanguage, String uiDirection) =>
      DiagnosticsReportProvider._(
        argument: (uiLanguage, uiDirection),
        from: this,
      );

  @override
  String toString() => r'diagnosticsReportProvider';
}

/// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
/// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
/// `rtl`).
///
/// It is read from the core when the page opens, again when the names are
/// turned on or off, and again when a server changes or a session's status
/// does (R8): nothing asks on a timer, and a report that couldn't be built
/// isn't asked for again on its own: the page says so, with a button.

abstract class _$DiagnosticsReport extends $AsyncNotifier<String> {
  late final _$args = ref.$arg as (String, String);
  String get uiLanguage => _$args.$1;
  String get uiDirection => _$args.$2;

  FutureOr<String> build(String uiLanguage, String uiDirection);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<AsyncValue<String>, String>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<AsyncValue<String>, String>,
              AsyncValue<String>,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args.$1, _$args.$2));
  }
}

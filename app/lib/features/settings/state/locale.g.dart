// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'locale.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The app's language (`localeProvider`), [AppLanguage.system] at start; #39
/// stores the choice.

@ProviderFor(LocaleNotifier)
final localeProvider = LocaleNotifierProvider._();

/// The app's language (`localeProvider`), [AppLanguage.system] at start; #39
/// stores the choice.
final class LocaleNotifierProvider
    extends $NotifierProvider<LocaleNotifier, AppLanguage> {
  /// The app's language (`localeProvider`), [AppLanguage.system] at start; #39
  /// stores the choice.
  LocaleNotifierProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'localeProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$localeNotifierHash();

  @$internal
  @override
  LocaleNotifier create() => LocaleNotifier();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(AppLanguage value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<AppLanguage>(value),
    );
  }
}

String _$localeNotifierHash() => r'70151754517cccf0400bbf69524f18cae97667ea';

/// The app's language (`localeProvider`), [AppLanguage.system] at start; #39
/// stores the choice.

abstract class _$LocaleNotifier extends $Notifier<AppLanguage> {
  AppLanguage build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<AppLanguage, AppLanguage>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<AppLanguage, AppLanguage>,
              AppLanguage,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}

// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'jump_to_date.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// How the thread asks for a day: [pickDateWithMaterial]. Tests set another.

@ProviderFor(threadDatePicker)
final threadDatePickerProvider = ThreadDatePickerProvider._();

/// How the thread asks for a day: [pickDateWithMaterial]. Tests set another.

final class ThreadDatePickerProvider
    extends $FunctionalProvider<DatePicker, DatePicker, DatePicker>
    with $Provider<DatePicker> {
  /// How the thread asks for a day: [pickDateWithMaterial]. Tests set another.
  ThreadDatePickerProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'threadDatePickerProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$threadDatePickerHash();

  @$internal
  @override
  $ProviderElement<DatePicker> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  DatePicker create(Ref ref) {
    return threadDatePicker(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(DatePicker value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<DatePicker>(value),
    );
  }
}

String _$threadDatePickerHash() => r'90a5faecbab5a3010405bc0abc7c5d73fac85c8a';

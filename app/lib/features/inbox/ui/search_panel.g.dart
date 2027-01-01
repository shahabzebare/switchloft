// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'search_panel.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// How the search panel asks for a range of days:
/// [pickDateRangeWithMaterial]. Tests set another.

@ProviderFor(searchDateRangePicker)
final searchDateRangePickerProvider = SearchDateRangePickerProvider._();

/// How the search panel asks for a range of days:
/// [pickDateRangeWithMaterial]. Tests set another.

final class SearchDateRangePickerProvider
    extends
        $FunctionalProvider<DateRangePicker, DateRangePicker, DateRangePicker>
    with $Provider<DateRangePicker> {
  /// How the search panel asks for a range of days:
  /// [pickDateRangeWithMaterial]. Tests set another.
  SearchDateRangePickerProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'searchDateRangePickerProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$searchDateRangePickerHash();

  @$internal
  @override
  $ProviderElement<DateRangePicker> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  DateRangePicker create(Ref ref) {
    return searchDateRangePicker(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(DateRangePicker value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<DateRangePicker>(value),
    );
  }
}

String _$searchDateRangePickerHash() =>
    r'f657fabec2a4505421993b623c2ad09c0b84149b';

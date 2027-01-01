// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'group_details.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
/// core stores them. The first read starts the core's refresh when they are
/// old; they are read again each time the group's chat changes, as when
/// that refresh ends or an event changes the group (R4). A read again
/// keeps the details that show until it comes, and when it fails.

@ProviderFor(GroupDetails)
final groupDetailsProvider = GroupDetailsFamily._();

/// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
/// core stores them. The first read starts the core's refresh when they are
/// old; they are read again each time the group's chat changes, as when
/// that refresh ends or an event changes the group (R4). A read again
/// keeps the details that show until it comes, and when it fails.
final class GroupDetailsProvider
    extends $AsyncNotifierProvider<GroupDetails, GroupInfoDto> {
  /// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
  /// core stores them. The first read starts the core's refresh when they are
  /// old; they are read again each time the group's chat changes, as when
  /// that refresh ends or an event changes the group (R4). A read again
  /// keeps the details that show until it comes, and when it fails.
  GroupDetailsProvider._({
    required GroupDetailsFamily super.from,
    required ChatRef super.argument,
  }) : super(
         retry: null,
         name: r'groupDetailsProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$groupDetailsHash();

  @override
  String toString() {
    return r'groupDetailsProvider'
        ''
        '($argument)';
  }

  @$internal
  @override
  GroupDetails create() => GroupDetails();

  @override
  bool operator ==(Object other) {
    return other is GroupDetailsProvider && other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$groupDetailsHash() => r'4446d531593cf2f34ab073b502da12896787b399';

/// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
/// core stores them. The first read starts the core's refresh when they are
/// old; they are read again each time the group's chat changes, as when
/// that refresh ends or an event changes the group (R4). A read again
/// keeps the details that show until it comes, and when it fails.

final class GroupDetailsFamily extends $Family
    with
        $ClassFamilyOverride<
          GroupDetails,
          AsyncValue<GroupInfoDto>,
          GroupInfoDto,
          FutureOr<GroupInfoDto>,
          ChatRef
        > {
  GroupDetailsFamily._()
    : super(
        retry: null,
        name: r'groupDetailsProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
  /// core stores them. The first read starts the core's refresh when they are
  /// old; they are read again each time the group's chat changes, as when
  /// that refresh ends or an event changes the group (R4). A read again
  /// keeps the details that show until it comes, and when it fails.

  GroupDetailsProvider call(ChatRef chat) =>
      GroupDetailsProvider._(argument: chat, from: this);

  @override
  String toString() => r'groupDetailsProvider';
}

/// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
/// core stores them. The first read starts the core's refresh when they are
/// old; they are read again each time the group's chat changes, as when
/// that refresh ends or an event changes the group (R4). A read again
/// keeps the details that show until it comes, and when it fails.

abstract class _$GroupDetails extends $AsyncNotifier<GroupInfoDto> {
  late final _$args = ref.$arg as ChatRef;
  ChatRef get chat => _$args;

  FutureOr<GroupInfoDto> build(ChatRef chat);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<AsyncValue<GroupInfoDto>, GroupInfoDto>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<AsyncValue<GroupInfoDto>, GroupInfoDto>,
              AsyncValue<GroupInfoDto>,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args));
  }
}

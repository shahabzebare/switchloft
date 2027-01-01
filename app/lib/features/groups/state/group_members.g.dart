// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'group_members.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// A group's members, as the core stores them, page by page (spec M3-22,
/// R6): filtered by the search through the core, after
/// [groupMembersSearchDebounce]. They are read again when the group's chat
/// changes, when a member's direct chat does (as its avatar), and when
/// `ContactAvatars` names one of them (D7).

@ProviderFor(GroupMembers)
final groupMembersProvider = GroupMembersFamily._();

/// A group's members, as the core stores them, page by page (spec M3-22,
/// R6): filtered by the search through the core, after
/// [groupMembersSearchDebounce]. They are read again when the group's chat
/// changes, when a member's direct chat does (as its avatar), and when
/// `ContactAvatars` names one of them (D7).
final class GroupMembersProvider
    extends $NotifierProvider<GroupMembers, GroupMembersState> {
  /// A group's members, as the core stores them, page by page (spec M3-22,
  /// R6): filtered by the search through the core, after
  /// [groupMembersSearchDebounce]. They are read again when the group's chat
  /// changes, when a member's direct chat does (as its avatar), and when
  /// `ContactAvatars` names one of them (D7).
  GroupMembersProvider._({
    required GroupMembersFamily super.from,
    required ChatRef super.argument,
  }) : super(
         retry: null,
         name: r'groupMembersProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$groupMembersHash();

  @override
  String toString() {
    return r'groupMembersProvider'
        ''
        '($argument)';
  }

  @$internal
  @override
  GroupMembers create() => GroupMembers();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(GroupMembersState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<GroupMembersState>(value),
    );
  }

  @override
  bool operator ==(Object other) {
    return other is GroupMembersProvider && other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$groupMembersHash() => r'b25940bcfaabdee828e356267a0dba955ccb38dc';

/// A group's members, as the core stores them, page by page (spec M3-22,
/// R6): filtered by the search through the core, after
/// [groupMembersSearchDebounce]. They are read again when the group's chat
/// changes, when a member's direct chat does (as its avatar), and when
/// `ContactAvatars` names one of them (D7).

final class GroupMembersFamily extends $Family
    with
        $ClassFamilyOverride<
          GroupMembers,
          GroupMembersState,
          GroupMembersState,
          GroupMembersState,
          ChatRef
        > {
  GroupMembersFamily._()
    : super(
        retry: null,
        name: r'groupMembersProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// A group's members, as the core stores them, page by page (spec M3-22,
  /// R6): filtered by the search through the core, after
  /// [groupMembersSearchDebounce]. They are read again when the group's chat
  /// changes, when a member's direct chat does (as its avatar), and when
  /// `ContactAvatars` names one of them (D7).

  GroupMembersProvider call(ChatRef chat) =>
      GroupMembersProvider._(argument: chat, from: this);

  @override
  String toString() => r'groupMembersProvider';
}

/// A group's members, as the core stores them, page by page (spec M3-22,
/// R6): filtered by the search through the core, after
/// [groupMembersSearchDebounce]. They are read again when the group's chat
/// changes, when a member's direct chat does (as its avatar), and when
/// `ContactAvatars` names one of them (D7).

abstract class _$GroupMembers extends $Notifier<GroupMembersState> {
  late final _$args = ref.$arg as ChatRef;
  ChatRef get chat => _$args;

  GroupMembersState build(ChatRef chat);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<GroupMembersState, GroupMembersState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<GroupMembersState, GroupMembersState>,
              GroupMembersState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args));
  }
}

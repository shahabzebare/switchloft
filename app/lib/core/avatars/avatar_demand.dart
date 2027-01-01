import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../bridge/core_api.dart';
import '../bridge/core_providers.dart';

part 'avatar_demand.g.dart';

/// A list that shows avatars (spec M3-22, D7).
enum AvatarSource {
  /// The inbox's chat list.
  inbox,

  /// The members of a group's drawer.
  groupMembers,
}

/// Which avatars the lists show now, and the one caller of
/// `CoreApi.ensureAvatars` (spec M3-17, R2; spec M3-22, D7). Each call of
/// it replaces the one before, so each list says what it shows here, and
/// this sends the union of every list's: the inbox's first, each chat
/// once, whenever one of them changes.
@Riverpod(keepAlive: true)
class AvatarDemand extends _$AvatarDemand {
  @override
  Map<AvatarSource, List<ChatRef>> build() => const {};

  /// [source] shows [chats] now: none when it closes.
  void show(AvatarSource source, List<ChatRef> chats) {
    state = {...state, source: List.unmodifiable(chats)};
    final union = {for (final source in AvatarSource.values) ...?state[source]}
        .toList();
    unawaited(
      ref
          .read(coreApiProvider)
          .ensureAvatars(union)
          .catchError(
            // Its type only: the text could say anything. The next stop asks
            // again.
            (Object error) => debugPrint(
              'Switchloft: avatars were not asked for: ${error.runtimeType}',
            ),
          ),
    );
  }
}

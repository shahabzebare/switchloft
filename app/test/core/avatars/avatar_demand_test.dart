// The one caller of ensureAvatars (spec M3-22, D7): the union of what every
// list shows, the inbox's first, each chat once.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/avatars/avatar_demand.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';

ChatRef _chat(String id) =>
    ChatRef(serverId: 'server-1', session: 'default', chatId: id);

void main() {
  test("each change sends every list's avatars, the inbox's first, each "
      'once', () async {
    final core = FakeCoreApi();
    final container = ProviderContainer(
      overrides: [coreApiProvider.overrideWithValue(core)],
    );
    addTearDown(container.dispose);
    final demand = container.read(avatarDemandProvider.notifier);
    final [a, b, c, d] = [
      for (final id in ['1@c.us', '2@c.us', '3@lid', '4@c.us']) _chat(id),
    ];

    demand.show(AvatarSource.inbox, [a, b]);
    demand.show(AvatarSource.groupMembers, [c, b]);
    demand.show(AvatarSource.inbox, [d]);
    demand.show(AvatarSource.groupMembers, const []);
    await pumpEventQueue();

    expect(core.ensureAvatarsCalls, [
      [a, b],
      [a, b, c],
      [d, c, b],
      [d],
    ]);
  });
}

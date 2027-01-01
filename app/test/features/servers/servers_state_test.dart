// serversProvider and sessionsByServerProvider (spec M1-20, design notes):
// ids plus DTOs, filled from the core's lists and kept up to date by the
// dispatcher's events, never by listing again (R2).
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/servers/state/servers.dart';
import 'package:switchloft/features/servers/state/sessions.dart';

/// Counts the lists it is asked for, and can change things while it lists.
class _CountingCore extends FakeCoreApi {
  _CountingCore({super.servers, super.sessions});

  int serverLists = 0;
  int sessionLists = 0;

  /// Runs while [listServers] or [listSessions] is answered.
  void Function()? whileListing;

  @override
  Future<List<ServerDto>> listServers() async {
    serverLists++;
    final listed = await super.listServers();
    whileListing?.call();
    return listed;
  }

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) async {
    sessionLists++;
    final listed = await super.listSessions(serverId: serverId);
    whileListing?.call();
    return listed;
  }
}

ProviderContainer _container(CoreApi core, {BridgeError? startError}) =>
    ProviderContainer.test(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        coreStartErrorProvider.overrideWithValue(startError),
      ],
    );

/// Reads the servers and keeps them alive, then lets the list come.
Future<ServersState> _servers(ProviderContainer container) async {
  container.listen(serversProvider, (_, _) {});
  await pumpEventQueue();
  return container.read(serversProvider);
}

/// Reads [serverId]'s sessions and keeps them alive, then lets the list
/// come.
Future<SessionsState> _sessions(
  ProviderContainer container,
  String serverId,
) async {
  final provider = sessionsByServerProvider(serverId);
  container.listen(provider, (_, _) {});
  await pumpEventQueue();
  return container.read(provider);
}

void main() {
  group('serversProvider', () {
    test('lists the servers once, oldest first', () async {
      final core = _CountingCore(
        servers: [
          fakeServer(),
          fakeServer(id: 'server-2', name: 'Home'),
        ],
      );
      final container = _container(core);
      final state = await _servers(container);
      expect(state.isLoaded, isTrue);
      expect(state.ids, ['server-1', 'server-2']);
      expect(state.byId['server-2']?.name, 'Home');
      expect(core.serverLists, 1);
    });

    test('a ServerChanged updates its server and adds a new one, without '
        'listing again', () async {
      final core = _CountingCore(servers: [fakeServer()]);
      final container = _container(core);
      await _servers(container);
      core.push([
        UiEvent.serverChanged(
          fakeServer(connection: const ConnectionDto.authFailed()),
        ),
        UiEvent.serverChanged(fakeServer(id: 'server-2', name: 'Home')),
      ]);
      final state = container.read(serversProvider);
      expect(state.ids, ['server-1', 'server-2']);
      expect(
        state.byId['server-1']?.connection,
        const ConnectionDto.authFailed(),
      );
      expect(core.serverLists, 1);
    });

    test('a change of a known server keeps the list of ids', () async {
      final core = FakeCoreApi(servers: [fakeServer()]);
      final container = _container(core);
      final before = (await _servers(container)).ids;
      core.push([UiEvent.serverChanged(fakeServer(name: 'Renamed'))]);
      expect(container.read(serversProvider).ids, same(before));
    });

    test('a change that comes before the list wins over it', () async {
      final core = _CountingCore(servers: [fakeServer(name: 'Old')]);
      core.whileListing = () =>
          core.push([UiEvent.serverChanged(fakeServer(name: 'New'))]);
      final container = _container(core);
      final state = await _servers(container);
      expect(state.ids, ['server-1']);
      expect(state.byId['server-1']?.name, 'New');
    });

    test('remove drops the server when the core is done, and a late event '
        'does not bring it back', () async {
      final core = FakeCoreApi(
        servers: [
          fakeServer(),
          fakeServer(id: 'server-2'),
        ],
      );
      final container = _container(core);
      await _servers(container);
      await container.read(serversProvider.notifier).remove('server-1');
      expect(container.read(serversProvider).ids, ['server-2']);
      expect(core.servers.map((s) => s.id), ['server-2']);

      core.push([UiEvent.serverChanged(fakeServer())]);
      expect(container.read(serversProvider).ids, ['server-2']);
    });

    test('a failed remove keeps the server', () async {
      final core = FakeCoreApi(servers: [fakeServer()]);
      final container = _container(core);
      await _servers(container);
      core.nextError = const BridgeError(
        code: ErrorCode.keychain,
        message: 'locked',
      );
      await expectLater(
        container.read(serversProvider.notifier).remove('server-1'),
        throwsA(isA<BridgeError>()),
      );
      expect(container.read(serversProvider).ids, ['server-1']);
    });

    test('add puts the new server at the end', () async {
      final core = FakeCoreApi(servers: [fakeServer()]);
      final container = _container(core);
      await _servers(container);
      final added = await container
          .read(serversProvider.notifier)
          .add(
            const AddServerInput(
              requestId: 'r1',
              baseUrl: 'https://two.example.com',
              apiKey: 'k',
            ),
          );
      final state = container.read(serversProvider);
      expect(state.ids, ['server-1', added.id]);
      expect(state.byId[added.id], added);
    });

    test('add keeps the newer event of the server it added', () async {
      final core = FakeCoreApi();
      final added = fakeServer(
        id: 'new',
        connection: const ConnectionDto.connecting(),
      );
      core.onAddServer = (_) async {
        core.push([UiEvent.serverChanged(fakeServer(id: 'new'))]);
        return added;
      };
      final container = _container(core);
      await _servers(container);
      await container
          .read(serversProvider.notifier)
          .add(
            const AddServerInput(
              requestId: 'r1',
              baseUrl: 'https://x',
              apiKey: 'k',
            ),
          );
      expect(
        container.read(serversProvider).byId['new']?.connection,
        const ConnectionDto.connected(),
      );
    });

    test('update puts what the core returned', () async {
      final core = FakeCoreApi(servers: [fakeServer()]);
      final container = _container(core);
      await _servers(container);
      await container
          .read(serversProvider.notifier)
          .update('server-1', const ServerPatchInput(name: 'Renamed'));
      expect(container.read(serversProvider).byId['server-1']?.name, 'Renamed');
    });

    test('a failed list is kept as the error', () async {
      const error = BridgeError(code: ErrorCode.store, message: 'disk full');
      final core = FakeCoreApi()..nextError = error;
      final container = _container(core);
      final state = await _servers(container);
      expect(state.error, error);
      expect(state.isLoaded, isFalse);
    });

    test('asks nothing when the core did not start', () async {
      final core = _CountingCore();
      final container = _container(
        core,
        startError: const BridgeError(code: ErrorCode.store, message: 'x'),
      );
      final state = await _servers(container);
      expect(state.ids, isEmpty);
      expect(core.serverLists, 0);
    });
  });

  group('sessionsByServerProvider (R2)', () {
    SessionRef ref(String name, [String server = 'server-1']) =>
        SessionRef(serverId: server, name: name);

    _CountingCore core() => _CountingCore(
      servers: [
        fakeServer(),
        fakeServer(id: 'server-2'),
      ],
      sessions: [
        fakeSession(),
        fakeSession(name: 'sales'),
        fakeSession(serverId: 'server-2', name: 'other'),
      ],
    );

    test("lists the server's sessions once", () async {
      final fake = core();
      final container = _container(fake);
      final state = await _sessions(container, 'server-1');
      expect(state.isLoaded, isTrue);
      expect(state.names, ['default', 'sales']);
      expect(fake.sessionLists, 1);
    });

    test('follows SessionUpsert, SessionStatus and SessionRemoved of its '
        'server only, without listing again', () async {
      final fake = core();
      final container = _container(fake);
      final provider = sessionsByServerProvider('server-1');
      await _sessions(container, 'server-1');

      fake.push([
        UiEvent.sessionUpsert(fakeSession(name: 'new')),
        UiEvent.sessionStatus(
          session: ref('sales'),
          status: const SessionStatusDto.scanQrCode(),
          statusData: const StatusDataDto.none(),
        ),
        UiEvent.sessionRemoved(ref('default')),
        UiEvent.sessionUpsert(fakeSession(serverId: 'server-2', name: 'x')),
        UiEvent.sessionRemoved(ref('other', 'server-2')),
      ]);
      final state = container.read(provider);
      expect(state.names, ['sales', 'new']);
      expect(
        state.byName['sales']?.status,
        const SessionStatusDto.scanQrCode(),
      );
      expect(fake.sessionLists, 1);
    });

    test(
      'a status change keeps the list of names and the other sessions',
      () async {
        final fake = core();
        final container = _container(fake);
        final provider = sessionsByServerProvider('server-1');
        final before = await _sessions(container, 'server-1');
        fake.push([
          UiEvent.sessionStatus(
            session: ref('sales'),
            status: const SessionStatusDto.failed(),
            statusData: const StatusDataDto.none(),
            statusAt: 42,
          ),
        ]);
        final after = container.read(provider);
        expect(after.names, same(before.names));
        expect(after.byName['default'], same(before.byName['default']));
        expect(after.byName['sales']?.status, const SessionStatusDto.failed());
        expect(after.byName['sales']?.statusAt, 42);
        expect(after.byName['sales']?.name, 'sales');
      },
    );

    test("a status change keeps the session's unread counts", () async {
      final fake = _CountingCore(
        servers: [fakeServer()],
        sessions: [
          const SessionDto(
            serverId: 'server-1',
            name: 'sales',
            status: SessionStatusDto.working(),
            statusData: StatusDataDto.none(),
            unreadChats: 2,
            unreadMessages: 5,
            unreadMentions: 1,
          ),
        ],
      );
      final container = _container(fake);
      final provider = sessionsByServerProvider('server-1');
      await _sessions(container, 'server-1');
      fake.push([
        UiEvent.sessionStatus(
          session: ref('sales'),
          status: const SessionStatusDto.stopped(),
          statusData: const StatusDataDto.none(),
        ),
      ]);
      final sales = container.read(provider).byName['sales'];
      expect(sales?.status, const SessionStatusDto.stopped());
      expect(
        (sales?.unreadChats, sales?.unreadMessages, sales?.unreadMentions),
        (2, 5, 1),
      );
    });

    test('events that come before the list win over it', () async {
      final fake = core();
      fake.whileListing = () => fake.push([
        UiEvent.sessionRemoved(ref('default')),
        UiEvent.sessionStatus(
          session: ref('sales'),
          status: const SessionStatusDto.stopped(),
          statusData: const StatusDataDto.none(),
        ),
      ]);
      final container = _container(fake);
      final state = await _sessions(container, 'server-1');
      expect(state.names, ['sales']);
      expect(state.byName['sales']?.status, const SessionStatusDto.stopped());
    });
  });
}

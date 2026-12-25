import 'dart:convert';
import 'dart:io';
import 'dart:typed_data' hide Int64List;

import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show ExternalLibrary, Int64List;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/android_player.dart';
import 'package:music_app/src/desktop/desktop_sync.dart';
import 'package:music_app/src/desktop/firewall.dart';
import 'package:music_app/src/desktop/phones_dialog.dart';
import 'package:music_app/src/home_page.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/lyrics_view.dart';
import 'package:music_app/src/phone_link.dart';
import 'package:music_app/src/rust/api/firewall.dart';
import 'package:music_app/src/rust/api/library.dart';
import 'package:music_app/src/rust/api/sync.dart';
import 'package:music_app/src/rust/frb_generated.dart';
import 'package:music_app/src/settings.dart';

/// The smallest sound file that the library accepts.
List<int> _wav({int seconds = 1}) {
  final data = ByteData(44 + 8000 * seconds);
  void text(int at, String text) => data.buffer.asUint8List(at).setAll(0, ascii.encode(text));
  text(0, 'RIFF');
  data.setUint32(4, data.lengthInBytes - 8, Endian.little);
  text(8, 'WAVEfmt ');
  data.setUint32(16, 16, Endian.little);
  data.setUint32(20, 1 | 1 << 16, Endian.little);
  data.setUint32(24, 8000, Endian.little);
  data.setUint32(28, 8000, Endian.little);
  data.setUint32(32, 1 | 8 << 16, Endian.little);
  text(36, 'data');
  data.setUint32(40, 8000 * seconds, Endian.little);
  return data.buffer.asUint8List();
}

/// The screens of both devices in one process, talking over a real network connection.
void main() {
  late Directory dir;
  late MusicLibrary computer, phone;
  final platformCalls = <String>[];
  Map<Object?, Object?>? queue;
  MockStreamHandlerEventSink? androidEvents;

  setUpAll(() async {
    final name = Platform.isWindows
        ? 'windows/music_bridge.dll'
        : Platform.isMacOS
        ? 'macos/libmusic_bridge.dylib'
        : 'linux/libmusic_bridge.so';
    await RustLib.init(externalLibrary: ExternalLibrary.open('build/native_assets/$name'));
    dir = await Directory.systemTemp.createTemp('music_app');
    final music = await Directory('${dir.path}/music').create();
    for (final song in ['Alpha', 'Bravo', 'Charlie']) {
      // All different, or the phone would take them for the same song.
      await File('${music.path}/$song.wav').writeAsBytes([..._wav(), ...utf8.encode(song)]);
    }
    await File('${music.path}/Bravo.lrc')
        .writeAsString('[00:00.10]First line\n[00:05.00]Last line');
    computer = await MusicLibrary.open(dir: '${dir.path}/computer/library');
    await computer.addFolder(path: music.path);
    await computer.scan().drain<void>();
    phone = await MusicLibrary.open(dir: '${dir.path}/phone/library');
  });

  tearDownAll(() async {
    try {
      await dir.delete(recursive: true);
    } on FileSystemException {
      // Windows refuses while a file is open. The folder is temporary anyway.
    }
  });

  /// Rust answers on real threads, which the fake clock of a widget test does not wait for.
  Future<void> waitFor(WidgetTester tester, String what, bool Function() condition) async {
    final waited = Stopwatch()..start();
    while (!condition()) {
      if (waited.elapsed > const Duration(seconds: 20)) fail('Waited too long for: $what');
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.pumpAndSettle();
  }

  bool shows(String text) => find.textContaining(text).evaluate().isNotEmpty;

  testWidgets('pair, sync, stream, download, remove', (tester) async {
    // Room for both screens side by side.
    tester.view
      ..physicalSize = const Size(1400, 1000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final messenger = tester.binding.defaultBinaryMessenger;
    String? copied;
    messenger
      ..setMockMethodCallHandler(const MethodChannel('music_app/platform'), (call) async {
        platformCalls.add(call.method);
        return switch (call.method) {
          'deviceName' => 'Test phone',
          'scanCode' => copied,
          _ => null,
        };
      })
      ..setMockMethodCallHandler(const MethodChannel('music_app/player'), (call) async {
        if (call.method == 'setQueue') queue = call.arguments as Map;
        return null;
      })
      ..setMockStreamHandler(
        const EventChannel('music_app/player_events'),
        MockStreamHandler.inline(
          onListen: (_, sink) {
            androidEvents = sink;
          },
        ),
      )
      ..setMockMethodCallHandler(SystemChannels.platform, (call) async {
        if (call.method == 'Clipboard.setData') copied = (call.arguments as Map)['text'] as String;
        return null;
      });

    await tester.runAsync(() async {
      final songs = await computer.trackIds(order: TrackOrder.title);
      await computer.createPlaylist(
        name: 'Road trip',
        tracks: Int64List.fromList([
          for (final i in [2, 1, 0]) songs.inner[i],
        ]),
      );
    });

    // The phone on the left, the computer on the right.
    final settings = Settings.load('${dir.path}/computer');
    final sharing = DesktopSync(computer, settings, dataDir: '${dir.path}/computer');
    addTearDown(sharing.dispose);
    final model = LibraryModel(phone, dataDir: '${dir.path}/phone');
    final sync = await tester.runAsync(
      () => PhoneSync.open(library_: phone, dataDir: '${dir.path}/phone'),
    );
    final link = PhoneLink(sync!, model);
    addTearDown(link.dispose);
    final phoneSettings = Settings.load('${dir.path}/phone');
    await tester.pumpWidget(
      Row(
        textDirection: TextDirection.ltr,
        children: [
          Expanded(
            child: MusicApp(
              home: HomePage(
                model: model,
                player: AndroidPlayer(phone, phoneSettings),
                link: link,
                settings: phoneSettings,
              ),
            ),
          ),
          Expanded(
            child: MusicApp(
              home: Scaffold(body: PhonesDialog(sync: sharing)),
            ),
          ),
        ],
      ),
    );
    await waitFor(tester, 'the empty phone', () => shows('Get music from my computer'));

    // Sharing is off until the user turns it on.
    expect(sharing.running, isFalse);
    expect(shows('Copy as text'), isFalse);
    await tester.tap(find.byType(Switch));
    await waitFor(tester, 'the code', () => shows('Copy as text'));
    expect(sharing.code!.modules, hasLength(sharing.code!.size * sharing.code!.size));
    await tester.tap(find.text('Copy as text'));
    await tester.pump();
    expect(copied, startsWith('musicapp://pair?'));

    await tester.tap(find.text('Get music from my computer'));
    await waitFor(tester, 'the sync page', () => shows('Scan the code'));
    final right = copied;
    copied = right!.replaceFirst('&s=', '&s=x');
    await tester.tap(find.text('Scan the code'));
    await waitFor(tester, 'the refusal', () => shows('already used or is too old'));
    copied = right;
    await tester.tap(find.text('Scan the code'));
    await waitFor(tester, 'the sync', () => shows('Synced just now'));
    expect(shows(Platform.localHostname), isTrue);
    await waitFor(tester, 'the phone on the computer', () => shows('Test phone'));
    expect(shows('Copy as text'), isFalse);
    expect(shows('Add a phone'), isTrue);
    await tester.tap(find.byType(BackButton));
    await waitFor(tester, 'the songs', () => shows('Alpha') && shows('Charlie'));
    expect(find.byIcon(Icons.computer), findsNWidgets(3));

    // A song that is not here gets a URL on this device, and that one works.
    await tester.tap(find.text('Bravo'));
    await waitFor(tester, 'the queue', () => queue != null);
    final url = (queue!['paths'] as List)[1] as String;
    expect(url, startsWith('http://127.0.0.1:'));
    final streamed = await tester.runAsync(
      () => HttpOverrides.runWithHttpOverrides(() async {
        final answer = await (await HttpClient().getUrl(Uri.parse(url))).close();
        return answer.expand((bytes) => bytes).toList();
      }, _RealHttp()),
    );
    expect(utf8.decode(streamed!.sublist(streamed.length - 5)), 'Bravo');

    // Its lyrics are only on the computer too.
    void playing(int? track, String? title) => androidEvents!.success({
      'playing': true,
      'advancing': false,
      'trackId': track,
      'title': title,
      'artist': null,
      'cover': null,
      'positionMs': 0,
      'durationMs': 60000,
      'error': null,
      'plays': Int64List(0),
      'lock': null,
    });
    playing(model.ids.inner[1], 'Bravo');
    await waitFor(tester, 'the song', () => find.text('Bravo').evaluate().length > 1);
    await tester.tap(find.text('Bravo').last);
    await waitFor(tester, 'the lyrics', () => shows('First line') && shows('Last line'));
    expect(find.byType(LyricsView), findsOneWidget);
    await tester.tap(find.byType(BackButton));
    playing(null, null);
    await tester.pumpAndSettle();

    // Download one song and see only what is on the phone.
    await tester.longPress(find.text('Bravo'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Download'));
    await waitFor(
      tester,
      'the download',
      () => find.byIcon(Icons.download_done).evaluate().isNotEmpty,
    );
    expect(platformCalls, contains('keepDownloading'));
    await tester.tap(find.byIcon(Icons.sort));
    await tester.pumpAndSettle();
    await tester.tap(find.byType(CheckedPopupMenuItem<TrackOrder>));
    await waitFor(tester, 'the shorter list', () => model.length == 1);
    expect(shows('Bravo') && !shows('Alpha'), isTrue);

    // The computer's playlist came along. Its places still belong to the right songs.
    await tester.tap(find.text('Playlists'));
    await waitFor(tester, 'the playlist', () => shows('Road trip'));
    await tester.tap(find.text('Road trip'));
    await waitFor(tester, 'its song', () => model.arrangeable && model.length == 1);
    expect(shows('Bravo'), isTrue);
    final place = model.keys.single;
    model.setPhoneOnly(false);
    await waitFor(tester, 'all its songs', () => model.length == 3);
    expect([for (var i = 0; i < 3; i++) model.row(i)!.title], ['Charlie', 'Bravo', 'Alpha']);
    expect(model.keys[1], place);
    expect([for (final id in model.ids.inner) model.isElsewhere(id)], [true, false, true]);
    await tester.tap(find.text('Songs'));
    await waitFor(tester, 'the whole list', () => !model.arrangeable && model.length == 3);

    // A song of the phone's own goes to the computer, and is one song with its copy afterwards.
    await tester.runAsync(() async {
      final own = await Directory('${dir.path}/own').create();
      await File('${own.path}/Delta.wav').writeAsBytes(_wav(seconds: 2));
      await phone.addFolder(path: own.path);
      await phone.scan().drain<void>();
      await model.reload();
    });
    await waitFor(tester, 'the new song', () => shows('Delta'));
    await tester.longPress(find.text('Delta'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Copy to my computer'));
    await waitFor(tester, 'the copy', () => find.byIcon(Icons.devices).evaluate().isNotEmpty);
    expect(File('${dir.path}/music/From phone/Delta.wav').existsSync(), isTrue);
    expect(model.length, 4);
    await tester.runAsync(() => sharing.setPhoneFolder('${dir.path}/own'));
    expect(sharing.error, isNull);

    // Removing the phone on the computer locks it out. It says so, and keeps its download.
    await tester.tap(find.byTooltip('Remove this phone. It keeps the songs it has downloaded.'));
    await waitFor(tester, 'the removal', () => !shows('Test phone'));
    link.syncNow();
    await tester.tap(find.byTooltip('Music from my computer'));
    await waitFor(tester, 'the reason', () => shows('no longer accepts this phone'));
    await tester.tap(find.text('Disconnect from this computer'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Disconnect'));
    await waitFor(tester, 'the end', () => !link.paired && model.length == 2);
    expect([for (var i = 0; i < 2; i++) model.row(i)!.title], ['Bravo', 'Delta']);

    await tester.runAsync(() => sharing.setOn(false));
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('the way through the firewall', (tester) async {
    final settings = Settings.load('${dir.path}/firewall');
    final firewall = _BlockedFirewall();
    final sharing = DesktopSync(
      computer,
      settings,
      dataDir: '${dir.path}/firewall',
      firewall: firewall,
    );
    addTearDown(sharing.dispose);
    await tester.pumpWidget(
      MusicApp(
        home: Scaffold(body: PhonesDialog(sync: sharing)),
      ),
    );
    expect(shows('Fix firewall'), isFalse);
    await tester.tap(find.byType(Switch));
    await waitFor(tester, 'the warning', () => shows('Windows Firewall keeps your phones out'));

    // Saying no changes nothing, and it can be tried again.
    await tester.tap(find.text('Fix firewall'));
    await tester.pumpAndSettle();
    expect(shows('Fix firewall'), isTrue);
    firewall.userAgrees = true;
    await tester.tap(find.text('Fix firewall'));
    await waitFor(tester, 'the next step', () => shows('treats this network as public'));
    await tester.tap(find.text('Open network settings'));
    expect(firewall.settingsOpened, isTrue);

    // The user changes it there and comes back.
    firewall.state = FirewallAccess.open;
    tester.binding
      ..handleAppLifecycleStateChanged(AppLifecycleState.inactive)
      ..handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await waitFor(tester, 'no warning', () => !shows('treats this network as public'));

    await tester.runAsync(() => sharing.setOn(false));
    await tester.pumpWidget(const SizedBox());
  });
}

/// Windows as the user left it: phones are blocked, and the network counts as public.
class _BlockedFirewall implements Firewall {
  var state = FirewallAccess.blocked;
  var userAgrees = false;
  var settingsOpened = false;

  @override
  Future<FirewallAccess> access() async => state;

  @override
  Future<bool> allowPhones() async {
    if (userAgrees) state = FirewallAccess.publicNetwork;
    return userAgrees;
  }

  @override
  Future<void> openNetworkSettings() async => settingsOpened = true;
}

/// Widget tests answer all requests with an error unless they are told not to.
class _RealHttp extends HttpOverrides {}

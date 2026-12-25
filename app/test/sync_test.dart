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
import 'package:music_app/src/desktop/desktop_player.dart';
import 'package:music_app/src/desktop/desktop_sync.dart';
import 'package:music_app/src/desktop/firewall.dart';
import 'package:music_app/src/desktop/phones_dialog.dart';
import 'package:music_app/src/home_page.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/lyrics_view.dart';
import 'package:music_app/src/phone_link.dart';
import 'package:music_app/src/phone_player.dart';
import 'package:music_app/src/rust/api/firewall.dart';
import 'package:music_app/src/rust/api/library.dart';
import 'package:music_app/src/rust/api/player.dart' as rust;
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
  final playerCalls = <MethodCall>[];
  Map<String, Object>? androidQueue;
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
      await File('${music.path}/$song.wav')
          .writeAsBytes([..._wav(seconds: 60), ...utf8.encode(song)]);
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

  testWidgets('pair, sync, control, download, copy, remove', (tester) async {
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
        playerCalls.add(call);
        return call.method == 'queue' ? androidQueue : null;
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
    final desktop = DesktopPlayer(
      (await tester.runAsync(
        () => rust.DesktopPlayer.open(
          library_: computer,
          dataDir: '${dir.path}/computer',
          name: 'Computer',
          libmpv: Platform.environment['MUSIC_PLAYER_LIBMPV'],
          silent: true,
        ),
      ))!,
      settings,
    );
    addTearDown(desktop.dispose);
    final sharing = DesktopSync(
      computer,
      settings,
      dataDir: '${dir.path}/computer',
      player: desktop,
    );
    addTearDown(sharing.dispose);
    final model = LibraryModel(phone, dataDir: '${dir.path}/phone');
    final sync = await tester.runAsync(
      () => PhoneSync.open(library_: phone, dataDir: '${dir.path}/phone'),
    );
    final link = PhoneLink(sync!, model);
    addTearDown(link.dispose);
    final phoneSettings = Settings.load('${dir.path}/phone');
    final player = PhonePlayer(AndroidPlayer(phone, phoneSettings), sync, link, phoneSettings);
    addTearDown(player.dispose);
    await tester.pumpWidget(
      Row(
        textDirection: TextDirection.ltr,
        children: [
          Expanded(
            child: MusicApp(
              home: HomePage(model: model, player: player, link: link, settings: phoneSettings),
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
    await waitFor(tester, 'the empty phone', () => shows('Connect my computer'));

    // Sharing is off until the user turns it on.
    expect(sharing.running, isFalse);
    expect(shows('Copy as text'), isFalse);
    await tester.tap(find.byType(Switch));
    await waitFor(tester, 'the code', () => shows('Copy as text'));
    expect(sharing.code!.modules, hasLength(sharing.code!.size * sharing.code!.size));
    await tester.tap(find.text('Copy as text'));
    await tester.pump();
    expect(copied, startsWith('musicapp://pair?'));

    await tester.tap(find.text('Connect my computer'));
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
    await tester.tap(find.text('Back'));
    await waitFor(tester, 'the tabs', () => shows('Library'));
    await tester.tap(find.text('Library'));
    await waitFor(tester, 'the songs', () => shows('Alpha') && shows('Charlie'));
    expect(
      find.byWidgetPredicate((w) => w is Icon && w.semanticLabel == 'Only on your computer'),
      findsNWidgets(3),
    );

    // A tap plays on the computer, although the song is not on this phone.
    final onLeft = find.byType(HomePage);
    Finder left(Finder finder) => find.descendant(of: onLeft, matching: finder);
    await waitFor(tester, 'the control', () => player.playsOnComputer && desktop.phones.isNotEmpty);
    expect(shows('Connected, can control the music'), isTrue);
    await tester.tap(find.text('Bravo'));
    await waitFor(tester, 'the song there', () => desktop.playing && desktop.title == 'Bravo');
    await waitFor(tester, 'the song here', () => player.computer?.playing ?? false);
    expect(playerCalls.map((call) => call.method), isNot(contains('setQueue')));
    expect(shows('Laptop'), isTrue);
    expect(player.trackId, model.ids.inner[1]);
    expect(player.duration, const Duration(seconds: 60));

    // Both sides pause and skip.
    await tester.tap(left(find.byTooltip('Pause')));
    await waitFor(tester, 'the pause', () => !desktop.playing && !player.playing);
    await tester.runAsync(desktop.toggle);
    await waitFor(tester, 'the music again', () => desktop.playing && player.playing);
    await tester.runAsync(desktop.next);
    await waitFor(tester, 'the next song', () => player.title == 'Charlie');
    await tester.runAsync(player.previous);
    await waitFor(tester, 'the song before', () => desktop.title == 'Bravo');
    await tester.runAsync(() => player.seek(const Duration(seconds: 30)));
    await waitFor(tester, 'the jump', () => desktop.position.inSeconds >= 30);
    await waitFor(tester, 'the jump here', () => player.position.inSeconds >= 30);
    await tester.runAsync(() => player.setVolume(40));
    await waitFor(tester, 'the volume', () => desktop.volume == 40);
    desktop.setVolume(70);
    await waitFor(tester, 'the volume here', () => player.computer!.volume == 70);

    Future<void> pressVolumeUp() => messenger.handlePlatformMessage(
      'music_app/platform',
      const StandardMethodCodec().encodeMethodCall(const MethodCall('volumeKey', 1)),
      (_) {},
    );

    // The volume keys are for the computer, and a bar says so.
    await pressVolumeUp();
    await pressVolumeUp();
    await waitFor(tester, 'the louder volume', () => desktop.volume == 80);
    expect(shows('Volume of '), isTrue);
    // It is gone after it has faded out.
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(shows('Volume of '), isFalse);

    // The lyrics are only on the computer too.
    await tester.tap(find.text('Bravo').last);
    await tester.pumpAndSettle();
    expect(shows(Platform.localHostname), isTrue);
    await tester.tap(find.text('Lyrics'));
    await waitFor(tester, 'the lyrics', () => shows('First line') && shows('Last line'));
    expect(find.byType(LyricsView), findsOneWidget);
    await tester.tap(find.text('Lyrics'));
    await tester.pumpAndSettle();

    // What comes next on the computer, and changing it from here.
    List<String> upNext() => [for (final item in player.computerQueue!.items) item.title];
    await tester.tap(find.text('Up next'));
    await waitFor(tester, 'the queue', () => upNext().length == 1);
    expect(upNext(), ['Charlie']);
    expect(player.source, 'Library');
    expect(desktop.queueInfo.source, 'Library');
    await tester.runAsync(() => player.addToQueue(model.ids, next: true));
    await waitFor(tester, 'more songs', () => upNext().length == 4);
    expect(upNext(), ['Alpha', 'Bravo', 'Charlie', 'Charlie']);
    final [alpha, bravo, _, last] = player.computerQueue!.items;
    await tester.runAsync(() => player.moveOnComputer(alpha.item, after: bravo.item));
    expect(upNext(), ['Bravo', 'Alpha', 'Charlie', 'Charlie']);
    await waitFor(tester, 'the move', () => desktop.queue[2] == bravo.item);
    await tester.tap(find.byTooltip('Options for Alpha').last);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Remove from the queue'));
    await waitFor(tester, 'the removal', () => !desktop.queue.contains(alpha.item));
    await waitFor(tester, 'the removal here', () => upNext().length == 3);
    await tester.runAsync(() => player.jumpOnComputer(last.item));
    await waitFor(tester, 'the jump to the last', () => player.title == 'Charlie');
    await waitFor(tester, 'nothing more', () => upNext().isEmpty);

    // A mix goes on with songs like the first one.
    await tester.runAsync(() => player.startMix(model.row(1)!));
    await waitFor(tester, 'the mix', () => player.title == 'Bravo' && upNext().length == 2);
    expect(player.computerQueue!.own, 0);
    expect(player.source, 'Mix from Bravo');
    expect(shows('Autoplay'), isTrue);
    await tester.tap(find.text('Up next'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Shuffle is off'));
    await waitFor(tester, 'shuffle', () => desktop.shuffle);
    await tester.tap(find.byTooltip('Shuffle is on'));
    await waitFor(tester, 'no shuffle', () => !desktop.shuffle);
    await tester.tap(find.byTooltip('Close'));
    await tester.pumpAndSettle();

    // The song cannot go on here, because this phone does not have it. It plays on, and the app says
    // why.
    Future<void> pickThisPhone() async {
      await tester.tap(find.byTooltip('Choose where to play'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('This phone'));
    }

    await pickThisPhone();
    await waitFor(tester, 'the reason', () => shows('Bravo is not on this phone'));
    expect(desktop.playing && player.playsOnComputer, isTrue);
    await tester.tap(find.textContaining('Keep playing on'));
    await tester.pumpAndSettle();
    expect(desktop.playing && player.playsOnComputer, isTrue);

    // Download one song and see only what is on the phone.
    await tester.tap(find.byTooltip('Options for Bravo'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Download to this phone'));
    await waitFor(tester, 'the download', () => model.row(1)?.place == TrackPlace.downloaded);
    expect(platformCalls, contains('keepDownloading'));
    await tester.tap(find.text('On this phone'));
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
    await tester.tap(find.text('Library'));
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

    // It plays there without a copy.
    await tester.tap(find.text('Delta'));
    await waitFor(tester, 'the song of the phone', () => desktop.title == 'Delta');
    await waitFor(tester, 'its sound', () => desktop.position.inMilliseconds > 300);
    expect(desktop.trackId, isNull);
    expect(player.trackId, model.ids.inner[3]);

    // What it plays goes on here at the same position, if the song is here. The computer goes quiet.
    await tester.runAsync(() => player.playFrom(model, 1));
    await waitFor(tester, 'the downloaded song', () => player.title == 'Bravo' && desktop.playing);
    await tester.runAsync(() => player.seek(const Duration(seconds: 30)));
    await waitFor(tester, 'the jump here', () => player.position.inSeconds >= 30);
    playerCalls.clear();
    await pickThisPhone();
    await waitFor(tester, 'the choice', () => player.computer == null && !desktop.playing);
    final moved = playerCalls.firstWhere((call) => call.method == 'setQueue').arguments as Map;
    expect(moved['titles'], ['Bravo', 'Delta']);
    expect(moved['positionMs'], greaterThanOrEqualTo(30000));
    expect(moved['playing'], isTrue);
    await pressVolumeUp();
    await tester.pump();
    expect(shows('Volume of '), isFalse);

    // A song that is not here does not start anywhere without asking.
    await tester.tap(find.text('Alpha'));
    await waitFor(tester, 'the question', () => shows('Alpha is not on this phone'));
    expect(shows('you chose to play on this phone'), isTrue);
    expect(shows('Download and play here'), isTrue);
    await tester.tapAt(const Offset(200, 10));
    await tester.pumpAndSettle();
    expect(desktop.playing, isFalse);
    playerCalls.clear();
    await tester.runAsync(() => player.playFrom(model, 1));
    final queue = playerCalls.single.arguments as Map;
    expect(queue['titles'], ['Bravo', 'Delta']);
    expect(queue['index'], 0);

    // Picking the computer moves the music over, at the same position.
    androidEvents!.success({
      'playing': true,
      'advancing': false,
      'trackId': model.ids.inner[1],
      'title': 'Bravo',
      'artist': null,
      'cover': null,
      'positionMs': 20000,
      'durationMs': 60000,
      'error': null,
      'plays': Int64List(0),
      'lock': null,
    });
    androidQueue = {
      'ids': Int64List.fromList([model.ids.inner[1], model.ids.inner[3]]).inner,
      'index': 0,
      'positionMs': 20000,
    };
    await waitFor(tester, 'the music here', () => player.playing && player.computer == null);
    await tester.runAsync(player.pickComputer);
    await waitFor(
      tester,
      'the music there',
      () => desktop.playing && desktop.title == 'Bravo' && desktop.position.inSeconds ~/ 10 == 2,
    );
    // The computer announces the song before its queue.
    await waitFor(tester, 'its queue', () => desktop.queueInfo.own == 2);
    expect(playerCalls.last.method, 'pause');
    expect(player.computer, isNotNull);

    await tester.tap(find.byTooltip('Options for Delta'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Copy to my computer'));
    await waitFor(tester, 'the copy', () => model.row(3)?.place == TrackPlace.both);
    expect(File('${dir.path}/music/From phone/Delta.wav').existsSync(), isTrue);
    expect(model.length, 4);
    await tester.runAsync(() => sharing.setPhoneFolder('${dir.path}/own'));
    expect(sharing.error, isNull);

    // Removing the phone on the computer locks it out. It says so, and keeps its download.
    await tester.tap(find.byTooltip('Remove this phone. It keeps the songs it has downloaded.'));
    await waitFor(tester, 'the removal', () => !shows('Test phone'));
    await waitFor(tester, 'the end of the control', () => player.error != null);
    await tester.tap(find.text('Alpha'));
    await waitFor(tester, 'the reason', () => shows('which cannot be reached now'));
    link.syncNow();
    await tester.tap(find.byTooltip('Settings'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('My computer'));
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

import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show ExternalLibrary;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/android_player.dart';
import 'package:music_app/src/home_page.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/lyrics_view.dart';
import 'package:music_app/src/now_playing_page.dart';
import 'package:music_app/src/phone_link.dart';
import 'package:music_app/src/phone_player.dart';
import 'package:music_app/src/player.dart';
import 'package:music_app/src/rust/api/library.dart';
import 'package:music_app/src/rust/api/player.dart' show Levelling;
import 'package:music_app/src/rust/api/sync.dart';
import 'package:music_app/src/rust/frb_generated.dart';
import 'package:music_app/src/settings.dart';
import 'package:music_app/src/settings/appearance_group.dart';
import 'package:music_app/src/star_rating.dart';

import '../integration_test/support.dart' show tone;

/// Playlists, ratings and lyrics of the phone app, on the real Rust library. Only the Android side
/// is faked.
void main() {
  late Directory dir;
  late MusicLibrary library;
  late LibraryModel model;
  late PhonePlayer player;
  late List<MethodCall> calls;
  late MockStreamHandlerEventSink events;

  setUpAll(() async {
    final name = Platform.isWindows
        ? 'windows/music_bridge.dll'
        : Platform.isMacOS
        ? 'macos/libmusic_bridge.dylib'
        : 'linux/libmusic_bridge.so';
    await RustLib.init(externalLibrary: ExternalLibrary.open('build/native_assets/$name'));
  });

  /// Rust answers on real threads, which the fake clock of a widget test does not wait for.
  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 4; i++) {
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 40)));
      await tester.pump(const Duration(milliseconds: 400));
    }
  }

  Future<void> start(WidgetTester tester) async {
    tester.view
      ..physicalSize = const Size(1080, 2400)
      ..devicePixelRatio = 2.75;
    addTearDown(tester.view.reset);
    await tester.runAsync(() async {
      dir = await Directory.systemTemp.createTemp('music_app');
      final paths = <String>[];
      for (final song in ['Alpha', 'Bravo', 'Charlie', 'Delta']) {
        final file = File('${dir.path}/$song.wav')..writeAsBytesSync(tone(1, artist: 'Testers'));
        paths.add(file.path);
      }
      File('${dir.path}/Alpha.lrc')
          .writeAsStringSync('[00:01.00]First line\n[00:05.00]Second line');
      library = await MusicLibrary.open(dir: '${dir.path}/library');
      await library.scanFiles(paths: paths).drain<void>();
    });
    calls = [];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(const MethodChannel('music_app/player'), (call) async {
      calls.add(call);
      return null;
    });
    messenger.setMockMethodCallHandler(
      const MethodChannel('music_app/platform'),
      (_) async => null,
    );
    messenger.setMockStreamHandler(
      const EventChannel('music_app/player_events'),
      MockStreamHandler.inline(
        onListen: (_, sink) {
          events = sink;
        },
      ),
    );
    model = LibraryModel(library, dataDir: dir.path);
    final settings = Settings.load(dir.path);
    final sync = (await tester.runAsync(
      () => PhoneSync.open(library_: library, dataDir: dir.path),
    ))!;
    final link = PhoneLink(sync, model);
    player = PhonePlayer(AndroidPlayer(library, settings), sync, link);
    await tester.pumpWidget(
      MusicApp(
        settings: settings,
        home: HomePage(model: model, player: player, link: link, settings: settings),
      ),
    );
    await settle(tester);
    addTearDown(() {
      link.dispose();
      sync.dispose();
      library.dispose();
      try {
        dir.deleteSync(recursive: true);
      } on FileSystemException {
        // Windows refuses while a file is open. It is a temporary folder.
      }
    });
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.tap(finder);
    await settle(tester);
  }

  List<String> titles() => [for (var i = 0; i < model.length; i++) model.row(i)!.title];
  int idOf(String title) => model.ids.inner[titles().indexOf(title)];

  void playing(String title, {int position = 0, List<int> plays = const []}) => events.success({
    'playing': true,
    'advancing': false,
    'trackId': idOf(title),
    'title': title,
    'artist': 'Testers',
    'cover': null,
    'positionMs': position,
    'durationMs': 60000,
    'error': null,
    'plays': Int64List.fromList(plays),
    'lock': null,
  });

  /// Makes a playlist of Alpha, Bravo and Charlie, and leaves it open.
  Future<void> makePlaylist(WidgetTester tester) async {
    await tap(tester, find.text('Playlists'));
    await tap(tester, find.widgetWithText(FilledButton, 'New playlist'));
    await tester.enterText(find.byType(TextField), 'Road trip');
    await tester.pump();
    await tap(tester, find.text('Create'));
    expect(find.text('This playlist is empty'), findsOneWidget);
    await tap(tester, find.text('Add songs'));
    for (final song in ['Alpha', 'Bravo', 'Charlie']) {
      await tap(tester, find.text(song));
    }
    expect(find.text('3 for Road trip'), findsOneWidget);
    await tap(tester, find.text('Add'));
  }

  testWidgets('a playlist is made, filled, rearranged and emptied by touch', (tester) async {
    await start(tester);
    await makePlaylist(tester);
    expect(model.playlist?.name, 'Road trip');
    expect(titles(), ['Alpha', 'Bravo', 'Charlie']);

    // One row down.
    final gesture = await tester.startGesture(
      tester.getCenter(find.byIcon(Icons.drag_handle).first),
    );
    await tester.pump(const Duration(milliseconds: 100));
    for (var i = 0; i < 8; i++) {
      await gesture.moveBy(const Offset(0, 10));
      await tester.pump(const Duration(milliseconds: 50));
    }
    await gesture.up();
    await settle(tester);
    expect(titles(), ['Bravo', 'Alpha', 'Charlie']);

    await tap(tester, find.text('Play'));
    expect(calls.last.method, 'setQueue');
    expect((calls.last.arguments as Map)['titles'], ['Bravo', 'Alpha', 'Charlie']);
    expect((calls.last.arguments as Map)['ids'], model.ids.inner);

    await tester.longPress(find.text('Alpha'));
    await settle(tester);
    await tap(tester, find.text('Remove from this playlist'));
    expect(titles(), ['Bravo', 'Charlie']);
    await tap(tester, find.text('Undo'));
    expect(titles(), ['Bravo', 'Alpha', 'Charlie']);

    // Back leads to all playlists, then to the songs.
    await tester.binding.handlePopRoute();
    await settle(tester);
    await tap(tester, find.byTooltip('Playlist options'));
    await tap(tester, find.text('Delete'));
    expect(find.text('Road trip'), findsNothing);
    await tap(tester, find.text('Undo'));
    expect(find.text('Road trip'), findsOneWidget);
    expect(find.text('Bravo'), findsNothing);
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(titles(), hasLength(4));
    expect(find.text('Delta'), findsOneWidget);
  });

  testWidgets('several songs are picked across a search', (tester) async {
    await start(tester);
    await makePlaylist(tester);
    await tap(tester, find.text('Songs'));
    await tester.longPress(find.text('Delta'));
    await settle(tester);
    await tap(tester, find.text('Select several songs'));
    await tester.enterText(find.byType(TextField), 'brav');
    await settle(tester);
    await tap(tester, find.text('Bravo'));
    expect(find.text('2 selected'), findsOneWidget);
    await tap(tester, find.byTooltip('Add to playlist'));
    await tap(tester, find.text('Road trip'));
    expect(find.text('2 selected'), findsNothing);
    await tap(tester, find.text('Playlists'));
    await tap(tester, find.text('Road trip'));
    expect(titles(), ['Alpha', 'Bravo', 'Charlie', 'Delta', 'Bravo']);
  });

  testWidgets('a rating shows in the list and fills a smart playlist', (tester) async {
    await start(tester);
    await tester.longPress(find.text('Bravo'));
    await settle(tester);
    await tap(
      tester,
      find.descendant(of: find.byType(StarRating), matching: find.byType(InkResponse)).at(4),
    );
    await tester.tapAt(const Offset(200, 40)); // Closes the sheet.
    await settle(tester);
    expect(find.text('5★'), findsOneWidget);

    await tap(tester, find.text('Playlists'));
    await tap(tester, find.text('New smart playlist'));
    await tester.enterText(find.widgetWithText(TextField, 'Name'), 'Best');
    await tap(tester, find.text('Genre'));
    await tap(tester, find.text('Rating').last);
    expect(find.text('1 song now'), findsOneWidget);
    await tap(tester, find.text('Create'));
    expect(model.playlist?.name, 'Best');
    expect(titles(), ['Bravo']);
    expect(find.byIcon(Icons.drag_handle), findsNothing);
  });

  testWidgets('the current song shows its rating and lyrics', (tester) async {
    await start(tester);
    playing('Alpha', position: 2000);
    await settle(tester);
    await tap(tester, find.text('Alpha').last);
    expect(find.byType(NowPlayingPage), findsOneWidget);
    expect(find.byType(LyricsView), findsOneWidget);
    await tap(tester, find.text('Second line'));
    expect(calls.last.method, 'seek');
    expect(calls.last.arguments, 5000);
    await tap(
      tester,
      find.descendant(of: find.byType(StarRating), matching: find.byType(InkResponse)).at(2),
    );
    expect(model.ratingOf(idOf('Alpha')), 3);

    playing('Bravo');
    await settle(tester);
    expect(find.text('This song has no lyrics'), findsOneWidget);
  });

  testWidgets('plays counted by Android are recorded once', (tester) async {
    await start(tester);
    final now = DateTime.now().millisecondsSinceEpoch;
    // The first song no longer exists, which must not hold up the others.
    playing('Alpha', plays: [987654, now, idOf('Charlie'), now]);
    await settle(tester);
    expect(calls.last.method, 'playsRecorded');
    expect(calls.last.arguments, 4);
    model.refreshRows();
    expect([for (var i = 0; i < 4; i++) model.row(i)!.playCount], [0, 0, 1, 0]);
  });

  testWidgets('the settings change the app and are kept', (tester) async {
    await start(tester);
    ThemeMode? theme() => tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode;
    await tap(tester, find.byTooltip('Settings'));
    await tap(tester, find.text('Volume levelling'));
    await tap(tester, find.text('Off'));
    expect(calls.last.method, 'setLevelling');
    expect(calls.last.arguments, 'off');
    expect(find.text('Off'), findsOneWidget);
    expect(theme(), ThemeMode.system);
    await tap(tester, find.text('Theme'));
    await tap(tester, find.text('Dark'));
    expect(theme(), ThemeMode.dark);
    final kept = Settings.load(dir.path);
    expect((kept.get(levellingSetting), kept.get(themeSetting)), (Levelling.off, ThemeMode.dark));

    await tester.ensureVisible(find.text('Licenses'));
    await tap(tester, find.text('Licenses'));
    await tester.pageBack();
    await settle(tester);
    await tester.pageBack();
    await settle(tester);
    await tap(tester, find.text('Alpha'));
    final queue = calls.last.arguments as Map;
    expect(queue['levelling'], 'off');
    expect(queue['trackGains'], hasLength(4));
  });
}

import 'dart:convert';
import 'dart:ffi' hide Size;
import 'dart:ffi' as ffi show Size;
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
import 'package:music_app/src/phone/cards.dart';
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
import 'package:music_app/src/tag_editor.dart';

import '../integration_test/support.dart' show tone;

/// Opens a file for reading and writing, as Android does for a song. Returns its descriptor.
int openFile(String path) {
  final libc = DynamicLibrary.process();
  final malloc = libc
      .lookupFunction<Pointer<Uint8> Function(ffi.Size), Pointer<Uint8> Function(int)>('malloc');
  final open = libc
      .lookupFunction<Int32 Function(Pointer<Uint8>, Int32), int Function(Pointer<Uint8>, int)>(
        'open',
      );
  final bytes = [...utf8.encode(path), 0];
  final name = malloc(bytes.length);
  name.asTypedList(bytes.length).setAll(0, bytes);
  return open(name, 2);
}

/// Playlists, ratings and lyrics of the phone app, on the real Rust library. Only the Android side
/// is faked.
void main() {
  late Directory dir;
  late MusicLibrary library;
  late LibraryModel model;
  late PhonePlayer player;
  late List<MethodCall> calls;
  late List<MethodCall> platformCalls;

  /// What the user answers when Android asks whether songs may be changed.
  late bool mayWrite;
  bool mayRead = true;
  List<String> audioFiles = [];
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
  /// A slow disk can need longer than that: [until] waits for what the test is about, up to 10 s.
  Future<void> settle(WidgetTester tester, {bool Function()? until}) async {
    for (var i = 0; i < 4 || (until != null && !until() && i < 100); i++) {
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
      await tester.pump(const Duration(milliseconds: 400));
    }
  }

  Future<void> start(
    WidgetTester tester, {
    Future<void> Function()? prepare,
    bool library_ = true,
    bool songs = true,
  }) async {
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
      if (songs) await library.scanFiles(paths: paths).drain<void>();
      await prepare?.call();
    });
    calls = [];
    platformCalls = [];
    mayWrite = true;
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(const MethodChannel('music_app/player'), (call) async {
      calls.add(call);
      return null;
    });
    messenger.setMockMethodCallHandler(const MethodChannel('music_app/platform'), (call) async {
      platformCalls.add(call);
      return switch (call.method) {
        'requestWriteAccess' => mayWrite,
        'requestAudioPermission' => mayRead,
        'audioFiles' => audioFiles,
        'openSong' => openFile(call.arguments as String),
        _ => null,
      };
    });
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
    player = PhonePlayer(AndroidPlayer(library, settings), sync, link, settings);
    await tester.pumpWidget(
      MusicApp(
        settings: settings,
        home: HomePage(model: model, player: player, link: link, settings: settings),
      ),
    );
    await settle(tester);
    if (library_) {
      await tester.tap(find.text('Library'));
      await settle(tester);
    }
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

  /// Saving goes back and forth between Rust and Android many times.
  Future<void> settleUntil(WidgetTester tester, bool Function() done) async {
    for (var i = 0; i < 25 && !done(); i++) {
      await settle(tester);
    }
    await settle(tester);
  }

  Future<void> tap(WidgetTester tester, Finder finder) async {
    await tester.tap(finder);
    await settle(tester);
  }

  /// Opens everything that can be done with a song.
  Future<void> menu(WidgetTester tester, String title) =>
      tap(tester, find.byTooltip('Options for $title'));

  Future<void> rate(WidgetTester tester, int stars) => tap(
    tester,
    find.descendant(of: find.byType(StarRating), matching: find.byType(InkResponse)).at(stars - 1),
  );

  List<String> titles() => [for (var i = 0; i < model.length; i++) model.row(i)!.title];
  int idOf(String title) => model.ids.inner[titles().indexOf(title)];

  void playing(
    String title, {
    int position = 0,
    List<int> plays = const [],
    String source = '',
    List<Map<String, Object?>>? outputs,
  }) => events.success({
    'source': source,
    'outputs': outputs,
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
    await tap(tester, find.text('New playlist'));
    await tester.enterText(find.byType(TextField), 'Road trip');
    await tester.pump();
    await tap(tester, find.text('Create'));
    expect(find.text('This playlist is empty'), findsOneWidget);
    await tap(tester, find.text('Add songs'));
    for (final song in ['Alpha', 'Bravo', 'Charlie']) {
      await tap(tester, find.text(song));
    }
    expect(find.text('3 for Road trip'), findsOneWidget);
    await tap(tester, find.text('Add 3 songs to Road trip'));
  }

  testWidgets('looking for songs says what comes of it', (tester) async {
    mayRead = false;
    audioFiles = [];
    await start(tester, library_: false, songs: false);
    final button = find.text('Find music on this phone');
    await tap(tester, button);
    expect(find.text('Sviri may not see your songs'), findsOneWidget);
    await tap(tester, find.text('Open the Android settings'));
    expect(platformCalls.last.method, 'openAppSettings');
    mayRead = true;
    await tester.tap(find.text('Look again on this phone'));
    await tester.pump();
    expect(find.byType(LinearProgressIndicator), findsOneWidget);
    await settle(tester);
    expect(find.text('No songs on this phone'), findsOneWidget);
    audioFiles = ['${dir.path}/Alpha.wav'];
    await tester.tap(find.text('Look again on this phone'));
    await settle(tester, until: () => model.length == 1 && !model.busy);
    expect(find.text('Found 1 song on this phone'), findsOneWidget);
    expect(find.text('Home'), findsWidgets);
  });

  testWidgets('a playlist is made, filled, rearranged and emptied by touch', (tester) async {
    await start(tester);
    await makePlaylist(tester);
    expect(model.playlist?.name, 'Road trip');
    expect(titles(), ['Alpha', 'Bravo', 'Charlie']);

    // One row down.
    await tap(tester, find.byTooltip('Move songs'));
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

    await tap(tester, find.text('Done'));
    expect(find.byIcon(Icons.drag_handle), findsNothing);
    await tap(tester, find.text('Play'));
    expect(calls.last.method, 'setQueue');
    expect((calls.last.arguments as Map)['titles'], ['Bravo', 'Alpha', 'Charlie']);
    expect((calls.last.arguments as Map)['ids'], model.ids.inner);

    await menu(tester, 'Alpha');
    await tap(tester, find.text('Remove from this playlist'));
    expect(titles(), ['Bravo', 'Charlie']);
    await tap(tester, find.text('Undo'));
    expect(titles(), ['Bravo', 'Alpha', 'Charlie']);

    // Back leads to all playlists, then to the start.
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
    await tap(tester, find.text('Library'));
    await tester.longPress(find.text('Delta'));
    await settle(tester);
    await tap(tester, find.byTooltip('Search'));
    await tester.enterText(find.byType(TextField), 'brav');
    await settle(tester);
    await tap(tester, find.text('Bravo'));
    expect(find.text('2 selected'), findsOneWidget);
    await tap(tester, find.text('Playlist'));
    await tap(tester, find.text('Road trip'));
    expect(find.text('2 selected'), findsNothing);
    await tap(tester, find.text('Playlists').last);
    if (model.playlist == null) await tap(tester, find.text('Road trip'));
    expect(titles(), ['Alpha', 'Bravo', 'Charlie', 'Delta', 'Bravo']);
  });

  testWidgets('a rating fills a smart playlist', (tester) async {
    await start(tester);
    await menu(tester, 'Bravo');
    await rate(tester, 5);
    await tester.tapAt(const Offset(200, 40)); // Closes the sheet.
    await settle(tester);
    expect(model.ratingOf(idOf('Bravo')), 5);

    await tap(tester, find.text('Playlists'));
    await tap(tester, find.text('New smart'));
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
    await tap(tester, find.text('Lyrics'));
    expect(find.byType(LyricsView), findsOneWidget);
    await tap(tester, find.text('Second line'));
    expect(calls.last.method, 'seek');
    expect(calls.last.arguments, 5000);
    await tap(tester, find.text('Lyrics'));
    await tap(tester, find.byTooltip('Rate'));
    await rate(tester, 3);
    expect(model.ratingOf(idOf('Alpha')), 3);

    playing('Bravo');
    await tap(tester, find.text('Lyrics'));
    expect(find.text('This song has no lyrics'), findsOneWidget);
  });

  testWidgets('Home shows what was played, and all playlists', (tester) async {
    await start(tester);
    await makePlaylist(tester);
    await tap(tester, find.text('Bravo'));
    playing('Bravo', source: 'Road trip');
    await settle(tester);
    playing(
      'Bravo',
      source: 'Road trip',
      plays: [idOf('Bravo'), DateTime.now().millisecondsSinceEpoch - 60000],
    );
    await settle(tester);
    await tap(tester, find.text('Home'));
    await settle(tester, until: () => find.text('Recently played').evaluate().isNotEmpty);
    final cards = tester.widgetList<CoverCard>(find.byType(CoverCard));
    expect(
      [for (final card in cards) card.title],
      ['Road trip', 'Bravo', 'Road trip', 'New playlist'],
    );
    await tap(tester, find.widgetWithText(CoverCard, 'Bravo'));
    expect((calls.last.arguments as Map)['source'], 'Recently played');
    await tap(tester, find.widgetWithText(CoverCard, 'Road trip').last);
    expect(find.text('Playlists'), findsWidgets);
    expect(model.playlist?.name, 'Road trip');
  });

  testWidgets('the music goes to another speaker', (tester) async {
    await start(tester);
    Map<String, Object?> output(int id, String kind, String? name, {bool used = false}) => {
      'id': id,
      'kind': kind,
      'name': name,
      'used': used,
    };
    playing(
      'Alpha',
      outputs: [output(1, 'speaker', null), output(2, 'bluetooth', 'Box', used: true)],
    );
    await settle(tester);
    await tap(tester, find.text('Alpha').last);
    await tap(tester, find.text('Box'));
    expect(calls.last.method, 'refreshOutputs');
    await tap(tester, find.text('Phone speaker'));
    expect(calls.where((call) => call.method == 'useOutput').single.arguments, 1);
    await tap(tester, find.text('Connect a Bluetooth speaker'));
    expect(platformCalls.last.method, 'openBluetooth');
  });

  testWidgets('a finger pulls the player down', (tester) async {
    await start(tester);
    playing('Alpha');
    await settle(tester);
    await tap(tester, find.text('Alpha').last);
    await tester.dragFrom(const Offset(200, 200), const Offset(0, 100));
    await settle(tester);
    expect(find.byType(NowPlayingPage), findsOneWidget);
    await tester.dragFrom(const Offset(200, 200), const Offset(0, 500));
    await settle(tester);
    expect(find.byType(NowPlayingPage), findsNothing);
  });

  testWidgets('plays counted by Android are recorded once', (tester) async {
    await start(tester);
    final now = DateTime.now().millisecondsSinceEpoch;
    // The first song no longer exists, which must not hold up the others.
    playing('Alpha', plays: [987654, now, idOf('Charlie'), now]);
    await settle(tester, until: () => calls.isNotEmpty);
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
    expect(theme(), ThemeMode.dark);
    await tap(tester, find.text('Light'));
    expect(theme(), ThemeMode.light);
    final kept = Settings.load(dir.path);
    expect((kept.get(levellingSetting), kept.get(themeSetting)), (Levelling.off, ThemeMode.light));

    await tester.ensureVisible(find.text('Licenses'));
    await tap(tester, find.text('Licenses'));
    await tester.pageBack();
    await settle(tester);
    await tap(tester, find.text('Back'));
    await settle(tester);
    await tap(tester, find.text('Alpha'));
    final queue = calls.last.arguments as Map;
    expect(queue['levelling'], 'off');
    expect(queue['trackGains'], hasLength(4));
  });

  Future<void> openEditor(WidgetTester tester, String title) async {
    await menu(tester, title);
    await tap(tester, find.text('Edit tags'));
  }

  Finder field(String label) => find.widgetWithText(TextField, label);
  File file(String name) => File('${dir.path}/$name.wav');

  testWidgets('a song on the phone is edited after Android allowed it', (tester) async {
    await start(tester);
    final before = file('Bravo').readAsBytesSync();
    await openEditor(tester, 'Bravo');
    await tester.enterText(field('Title'), 'Zulu');
    await tester.pump();

    mayWrite = false;
    await tap(tester, find.text('Save'));
    expect(find.textContaining('Nothing was saved'), findsOneWidget);
    expect(find.text('Zulu'), findsOneWidget, reason: 'the text is not lost');
    expect(platformCalls.last.method, 'requestWriteAccess');
    expect(file('Bravo').readAsBytesSync(), before);

    mayWrite = true;
    await tap(tester, find.text('Save'));
    await settleUntil(tester, () => titles().contains('Zulu'));
    expect(find.byType(TagEditor), findsNothing);
    expect(titles(), ['Alpha', 'Charlie', 'Delta', 'Zulu']);
    expect(platformCalls.last.method, 'closeSong');
    expect(calls.last.method, 'updateTracks');
    expect((calls.last.arguments as Map)['titles'], ['Zulu']);
    expect(file('Bravo').readAsBytesSync(), isNot(before));
  }, skip: Platform.isWindows);

  testWidgets('several songs are edited together, and a bad one is named', (tester) async {
    await start(tester);
    await menu(tester, 'Alpha');
    await tap(tester, find.text('Select several'));
    await tap(tester, find.text('Bravo'));
    await tap(tester, find.byTooltip('More'));
    await tap(tester, find.text('Edit tags'));
    expect(find.text('2 songs'), findsOneWidget);
    expect(field('Title'), findsNothing);
    await tester.enterText(field('Album'), 'Together');
    await tester.pump();
    file('Bravo').deleteSync();
    await tap(tester, find.text('Save'));
    await settleUntil(tester, () => find.textContaining('could not').evaluate().isNotEmpty);
    expect(find.textContaining('1 of 2 songs could not be saved. They were left'), findsOneWidget);
    expect(find.textContaining('Bravo: '), findsOneWidget);
    await tester.binding.handlePopRoute();
    await settle(tester);
    expect(model.row(titles().indexOf('Alpha'))!.album, 'Together');
  }, skip: Platform.isWindows);

  testWidgets('going back asks before it throws away what was typed', (tester) async {
    await start(tester);
    await openEditor(tester, 'Bravo');
    await tester.enterText(field('Title'), 'Zulu');
    await tester.pump();
    await tester.binding.handlePopRoute();
    await settle(tester);
    await tap(tester, find.text('Keep editing'));
    expect(find.text('Zulu'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await settle(tester);
    await tap(tester, find.text('Discard'));
    expect(find.byType(TagEditor), findsNothing);
    expect(titles(), contains('Bravo'));
  });

  testWidgets('an edit that was cut short is offered for repair', (tester) async {
    late Uint8List before;
    await start(
      tester,
      library_: false,
      prepare: () {
        final id = library.search(text: 'Bravo');
        return id.then((ids) {
          before = file('Bravo').readAsBytesSync();
          final backup = Directory('${dir.path}/library/edits/${ids.inner.single}')
            ..createSync(recursive: true);
          final edited = [...before]..fillRange(before.length ~/ 2, before.length, 7);
          File('${backup.path}/old').writeAsBytesSync(before);
          File('${backup.path}/new').writeAsBytesSync(edited);
          final half = [...edited]
            ..setRange(before.length - 9, before.length, before.skip(before.length - 9));
          file('Bravo').writeAsBytesSync(half);
        });
      },
    );
    expect(find.text('Repair your music?'), findsOneWidget);
    expect(find.textContaining('the tags of Bravo'), findsOneWidget);
    await tap(tester, find.text('Repair'));
    await settleUntil(tester, () => find.text('Your music is repaired').evaluate().isNotEmpty);
    expect(find.text('Your music is repaired'), findsOneWidget);
    expect(file('Bravo').readAsBytesSync(), before);
    expect((await tester.runAsync(library.interruptedEdits))!.inner, isEmpty);
  }, skip: Platform.isWindows);
}

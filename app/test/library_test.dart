import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show ExternalLibrary;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/android_player.dart';
import 'package:music_app/src/home_page.dart';
import 'package:music_app/src/phone/song_tile.dart';
import 'package:music_app/src/phone_link.dart';
import 'package:music_app/src/phone_player.dart';
import 'package:music_app/src/rust/api/library.dart';
import 'package:music_app/src/rust/api/sync.dart';
import 'package:music_app/src/rust/frb_generated.dart';
import 'package:music_app/src/settings.dart';
import 'package:music_app/src/track_list.dart';

/// Runs the real UI on the real Rust library. Only the Android player is faked.
void main() {
  late Directory dir;
  late MusicLibrary library;
  late LibraryModel model;
  late PhoneSync sync;
  late List<MethodCall> playerCalls;

  setUpAll(() async {
    final name = Platform.isWindows
        ? 'windows/music_bridge.dll'
        : Platform.isMacOS
        ? 'macos/libmusic_bridge.dylib'
        : 'linux/libmusic_bridge.so';
    await RustLib.init(externalLibrary: ExternalLibrary.open('build/native_assets/$name'));
    dir = await Directory.systemTemp.createTemp('music_app');
    library = await MusicLibrary.open(dir: dir.path);
    await library.fillWithTestTracks(dir: dir.path, count: 1000).drain<void>();
    model = LibraryModel(library, dataDir: dir.path);
    sync = await PhoneSync.open(library_: library, dataDir: dir.path);
    while (!model.loaded) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
  });

  tearDownAll(() async {
    sync.dispose();
    library.dispose();
    try {
      await dir.delete(recursive: true);
    } on FileSystemException {
      // Windows refuses while a file is open, such as a cover that a test did not wait for. The
      // folder is in the system's temporary folder, so nothing is lost by leaving it.
    }
  });

  Future<void> start(WidgetTester tester) async {
    playerCalls = [];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(const MethodChannel('music_app/player'), (call) async {
      playerCalls.add(call);
      return null;
    });
    messenger.setMockMethodCallHandler(
      const MethodChannel('music_app/platform'),
      (_) async => null,
    );
    messenger.setMockStreamHandler(
      const EventChannel('music_app/player_events'),
      MockStreamHandler.inline(onListen: (_, _) {}),
    );
    final link = PhoneLink(sync, model);
    addTearDown(link.dispose);
    final settings = Settings.load(dir.path);
    await tester.pumpWidget(
      MusicApp(
        home: HomePage(
          model: model,
          player: PhonePlayer(AndroidPlayer(library, settings), sync, link, settings),
          link: link,
          settings: settings,
        ),
      ),
    );
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 200)));
    await tester.pump();
    await tester.tap(find.text('Library'));
    await tester.pump();
    await tester.pump();
  }

  /// Rust answers on real threads, which the fake clock of a widget test does not wait for.
  Future<void> settle(WidgetTester tester) async {
    // Twice, because one answer can lead to another question.
    for (var i = 0; i < 2; i++) {
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
      await tester.pump();
    }
  }

  testWidgets('scrolls from the first to the last track', (tester) async {
    await start(tester);
    expect(find.text(model.row(0)!.title), findsOneWidget);
    final controller = tester.widget<TrackList>(find.byType(TrackList)).controller;
    controller.jumpTo(controller.position.maxScrollExtent);
    await tester.pump();
    expect(find.text(model.row(999)!.title), findsOneWidget);
  });

  testWidgets('search narrows the list and clearing it brings everything back', (tester) async {
    await start(tester);
    await tester.tap(find.byTooltip('Search'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'emigre 77');
    await settle(tester);
    expect(find.byType(SongTile), findsWidgets);
    await tester.enterText(find.byType(TextField), 'no such song');
    await settle(tester);
    expect(find.text('No matches'), findsOneWidget);
    expect(find.byType(SongTile), findsNothing);
    await tester.tap(find.byTooltip('Clear search'));
    await settle(tester);
    await tester.tap(find.byTooltip('Back'));
    await tester.pumpAndSettle();
    expect(find.text(model.row(0)!.title), findsOneWidget);
  });

  testWidgets('tapping a track sends the queue once, then only jumps', (tester) async {
    await start(tester);
    await tester.tap(find.text(model.row(2)!.title));
    await settle(tester);
    expect(playerCalls.single.method, 'setQueue');
    final arguments = playerCalls.single.arguments as Map;
    expect(arguments['index'], 2);
    expect((arguments['titles'] as List)[2], model.row(2)!.title);
    expect(arguments['paths'], hasLength(1000));

    await tester.tap(find.text(model.row(4)!.title));
    await settle(tester);
    expect(playerCalls.last.method, 'jumpTo');
    expect(playerCalls.last.arguments, 4);
  });
}

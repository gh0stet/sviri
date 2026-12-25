import 'dart:io';
import 'dart:typed_data';

import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/desktop/desktop_page.dart';
import 'package:music_app/src/desktop/desktop_player.dart';
import 'package:music_app/src/desktop/side_panel.dart';
import 'package:music_app/src/tag_editor.dart';
import 'package:music_app/src/desktop/track_table.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/rust/frb_generated.dart';

import 'support.dart';

/// The samples of a WAV file, without the tags around them.
Uint8List _audio(File file) {
  final bytes = file.readAsBytesSync();
  final data = ByteData.sublistView(bytes);
  var at = 12;
  while (String.fromCharCodes(bytes, at, at + 4) != 'data') {
    final size = data.getUint32(at + 4, Endian.little);
    at += 8 + size + size % 2;
  }
  return Uint8List.sublistView(bytes, at + 8, at + 8 + data.getUint32(at + 4, Endian.little));
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  late Directory dir;
  late Directory music;
  late LibraryModel model;
  late DesktopPlayer player;
  late FakeDialogs dialogs;

  Future<void> start(WidgetTester tester) async {
    final page = await openHome(
      '${dir.path}/data',
      libmpv: Platform.environment['MUSIC_PLAYER_LIBMPV'],
      silent: true,
    );
    DesktopPage(:model, :player) = page as DesktopPage;
    await tester.pumpWidget(MusicApp(home: page));
  }

  Finder inTable(String text) =>
      find.descendant(of: find.byType(TrackTable), matching: find.text(text));

  Future<void> rightClick(WidgetTester tester, Finder what, String choice) async {
    await tester.tap(what, buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text(choice).last);
    await tester.pumpAndSettle();
  }

  Future<void> withKey(LogicalKeyboardKey key, Future<void> Function() action) async {
    await simulateKeyDownEvent(key);
    await action();
    await simulateKeyUpEvent(key);
  }

  Future<void> type(WidgetTester tester, String label, String text) =>
      tester.enterText(find.widgetWithText(TextField, label), text);

  List<String> titles() => [for (var i = 0; i < model.length; i++) model.row(i)!.title];

  testWidgets('playlists, ratings, tags, lyrics and a queue that survives', (tester) async {
    dir = await Directory.systemTemp.createTemp('music_app');
    music = await Directory('${dir.path}/Songs é').create();
    for (final name in ['Alpha', 'Bravo', 'Charlie', 'Delta']) {
      await File('${music.path}/$name.wav').writeAsBytes(tone(name == 'Delta' ? 3 : 40));
    }
    dialogs = FakeDialogs(music.path);
    FileSelectorPlatform.instance = dialogs;
    await RustLib.init();
    await start(tester);
    await waitFor(tester, 'the first-run page', () => shows('Choose a folder'));
    await tester.tap(find.text('Choose a folder'));
    await waitFor(tester, 'the start page', () => shows('Recently added'));
    await tester.tap(find.widgetWithText(ListTile, 'Songs'));
    await waitFor(tester, 'the songs', () => shows('4 songs'));

    // Two songs that are not next to each other become a playlist.
    await tester.tap(inTable('Charlie'));
    await withKey(LogicalKeyboardKey.controlLeft, () => tester.tap(inTable('Alpha')));
    await tester.pump();
    expect(find.text('2 of 4 songs selected'), findsOneWidget);
    await rightClick(tester, inTable('Alpha'), 'Add to playlist');
    await type(tester, 'Name', 'Mix');
    await tester.pump();
    await tester.tap(find.text('Create'));
    await waitFor(tester, 'the playlist', () => model.playlists.isNotEmpty);
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(ListTile, 'Mix'));
    await waitFor(
      tester,
      'its songs',
      () => find.textContaining('Playlist · 2 songs').evaluate().isNotEmpty,
    );
    expect(titles(), ['Alpha', 'Charlie']);

    // Rearranged with the mouse and with the keyboard.
    final handle = find.byIcon(Icons.drag_indicator);
    await tester.timedDrag(handle.first, const Offset(0, 60), const Duration(milliseconds: 400));
    await waitFor(tester, 'the new order', () => titles().join(' ') == 'Charlie Alpha');
    await tester.pumpAndSettle();
    await tester.tap(inTable('Alpha'));
    await tester.pump();
    await withKey(
      LogicalKeyboardKey.altLeft,
      () => tester.sendKeyEvent(LogicalKeyboardKey.arrowUp),
    );
    await waitFor(tester, 'the old order', () => titles().join(' ') == 'Alpha Charlie');

    // Removed and put back.
    await tester.sendKeyEvent(LogicalKeyboardKey.delete);
    await waitFor(tester, 'the removal', () => titles().join(' ') == 'Charlie');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Undo'));
    await waitFor(tester, 'the song', () => titles().join(' ') == 'Alpha Charlie');

    // Out to a file and in again. The file must not take the place of a song.
    dialogs.answer = '${music.path}/Alpha.wav';
    final alpha = File('${music.path}/Alpha.wav');
    final alphaBefore = alpha.readAsBytesSync();
    await rightClick(tester, find.widgetWithText(ListTile, 'Mix'), 'Export as M3U');
    final exported = File('${music.path}/Alpha.wav.m3u8');
    await waitFor(tester, 'the file', exported.existsSync);
    expect(alpha.readAsBytesSync(), alphaBefore);
    await exported.writeAsString('Gone.mp3\n', mode: FileMode.append);
    dialogs.answer = exported.path;
    await tester.tap(find.byTooltip('Add a playlist'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Import M3U'));
    await waitFor(tester, 'the report', () => shows('Found 2 of 3 songs') && shows('Gone.mp3'));
    await tester.tap(find.text('Close'));
    await tester.pumpAndSettle();
    expect(model.playlists, hasLength(2));

    // A rating from the keyboard, and a smart playlist that finds it.
    await tester.tap(find.widgetWithText(ListTile, 'Songs'));
    await waitFor(tester, 'all songs', () => shows('4 songs'));
    await tester.tap(inTable('Bravo'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.digit5);
    await waitFor(tester, 'the rating', () => model.row(1)!.rating == 5);
    await tester.tap(find.byTooltip('Add a playlist'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('New smart playlist'));
    await tester.pumpAndSettle();
    await type(tester, 'Name', 'Best');
    await tester.pump();
    expect(find.text('Fill in every rule'), findsOneWidget);
    await tester.tap(find.text('Genre'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Rating').last);
    await tester.pumpAndSettle();
    await waitFor(tester, 'the count', () => shows('1 song now'));
    await tester.tap(find.text('Create'));
    await waitFor(
      tester,
      'the smart playlist',
      () => find.textContaining('Smart playlist · 1 song').evaluate().isNotEmpty,
    );
    expect(titles(), ['Bravo']);

    // A short song is played to its end and counted.
    await tester.tap(find.widgetWithText(ListTile, 'Songs'));
    await waitFor(tester, 'all songs', () => shows('4 songs'));
    await tester.tap(inTable('Delta'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await waitFor(tester, 'the play', () => model.row(3)!.playCount == 1);

    // The song that is playing gets a new title and lyrics, and plays on.
    await tester.tap(inTable('Bravo'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await waitFor(tester, 'Bravo', () => player.playing && player.title == 'Bravo');
    await player.seek(const Duration(seconds: 10));
    await waitFor(tester, '10 s', () => player.position > const Duration(milliseconds: 10200));
    final bravo = File('${music.path}/Bravo.wav');
    final bravoAudio = Uint8List.fromList(_audio(bravo));
    await rightClick(tester, inTable('Bravo'), 'Edit tags');
    await waitFor(tester, 'the editor', () => shows('Album artist'));
    await type(tester, 'Title', 'Renamed é');
    await tester.tap(find.text('Lyrics'));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.descendant(of: find.byType(TagEditor), matching: find.byType(TextField)),
      '[00:01.00]First\n[00:20.00]Second\n[00:35.00]Third',
    );
    await tester.pump();
    final before = player.position;
    await tester.tap(find.text('Save'));
    await waitFor(tester, 'the new title', () => player.title == 'Renamed é');
    await waitFor(tester, 'music', () => player.position > before);
    expect(player.playing, isTrue);
    expect(player.position, lessThan(before + const Duration(seconds: 5)));
    expect(_audio(bravo), bravoAudio);
    expect(music.listSync(), hasLength(5), reason: 'nothing is left behind');
    await tester.pumpAndSettle();

    // Synced lyrics lead to their place in the song.
    await tester.tap(find.byTooltip('Show the lyrics'));
    await waitFor(tester, 'the lyrics', () => shows('Second'));
    await tester.tap(find.text('Second'));
    await waitFor(tester, 'the line', () => player.position > const Duration(seconds: 20));
    await tester.pumpAndSettle();
    Color? color(String line) => tester
        .widget<Text>(find.descendant(of: find.byType(LyricsPanel), matching: find.text(line)))
        .style!
        .color;
    expect(color('Second'), isNot(color('First')));
    expect(color('Third'), color('First'));

    await tester.tap(find.byTooltip('Hide the lyrics'));
    await tester.pumpAndSettle();

    // Several songs at once. What is not touched stays.
    await tester.tap(inTable('Alpha'));
    await tester.pump();
    await withKey(LogicalKeyboardKey.controlLeft, () async {
      await tester.sendKeyEvent(LogicalKeyboardKey.keyA);
    });
    await tester.pump();
    await rightClick(tester, inTable('Alpha'), 'Edit tags');
    await waitFor(tester, 'the editor', () => shows('Save to 4 songs'));
    await type(tester, 'Album', 'Together');
    await tester.pump();
    await tester.tap(find.text('Save to 4 songs'));
    await waitFor(tester, 'the album', () {
      return !shows('Save to 4 songs') &&
          model.length == 4 &&
          [0, 1, 2, 3].every((i) => model.row(i)!.album == 'Together');
    });
    expect(titles(), ['Alpha', 'Charlie', 'Delta', 'Renamed é']);
    expect(_audio(bravo), bravoAudio);

    // A restart, a moment after the queue was changed and paused.
    await player.toggle();
    await waitFor(tester, 'the pause', () => !player.playing);
    final queue = await player.queueTracks();
    final position = player.position;
    await tester.runAsync(() => Future<void>.delayed(const Duration(seconds: 2)));
    await tester.pumpWidget(const SizedBox());
    player.dispose();
    model.dispose();
    await start(tester);
    await waitFor(tester, 'the queue', () => player.title == 'Renamed é');
    expect((await player.queueTracks()).inner, queue.inner);
    expect(player.playing, isFalse);
    expect((player.position - position).abs(), lessThan(const Duration(milliseconds: 50)));
    await player.toggle();
    await waitFor(tester, 'the music', () => player.playing && player.position > position);
    expect(player.position, lessThan(position + const Duration(seconds: 5)));

    await player.toggle();
    await tester.pumpWidget(const SizedBox());
  });
}

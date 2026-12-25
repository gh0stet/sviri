import 'dart:io';

import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/desktop/desktop_page.dart';
import 'package:music_app/src/desktop/desktop_player.dart';
import 'package:music_app/src/desktop/queue_panel.dart';
import 'package:music_app/src/rust/frb_generated.dart';
import 'package:music_app/src/settings/desktop_settings.dart';
import 'package:music_app/src/settings/settings_page.dart';

import 'support.dart';

/// Songs that are opened from a file manager. On Windows the runner opens them, not Dart, and this
/// does not cover it.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('play a file and its neighbours without adding them to the library', (tester) async {
    final dir = await Directory.systemTemp.createTemp('music_app');
    final music = await Directory('${dir.path}/Library').create();
    await File('${music.path}/Alpha.wav').writeAsBytes(tone(20));
    await File('${music.path}/Bravo.wav').writeAsBytes(tone(20));
    final stick = await Directory('${dir.path}/Stick é').create();
    for (final name in ['2 Two', '10 Ten', '1 One']) {
      await File('${stick.path}/$name.wav').writeAsBytes(tone(20, artist: 'Visitors'));
    }
    await File('${stick.path}/readme.txt').writeAsString('Not a song');
    FileSelectorPlatform.instance = FakeDialogs(music.path);

    await RustLib.init();
    Future<DesktopPlayer> start({String? file}) async {
      final page = await openHome(
        '${dir.path}/data',
        file: file,
        libmpv: Platform.environment['MUSIC_PLAYER_LIBMPV'],
        silent: true,
      );
      await tester.pumpWidget(MusicApp(key: UniqueKey(), home: page));
      return (page as DesktopPage).player;
    }

    List<String> queued(DesktopPlayer player) => [
      for (final i in player.queue) player.queueTitle(i),
    ];

    var player = await start();
    await waitFor(tester, 'the first-run page', () => shows('Choose a folder'));
    await tester.tap(find.text('Choose a folder'));
    await waitFor(tester, 'the start page', () => shows('Recently added'));
    await tester.tap(find.widgetWithText(ListTile, 'Songs'));
    await waitFor(tester, 'the songs', () => shows('2 songs'));
    final page = tester.widget<DesktopPage>(find.byType(DesktopPage));
    await player.playFrom(page.model, 0);
    await waitFor(tester, 'the library', () => player.title == 'Alpha' && player.playing);

    // Only shown on laptops that need it, which a test computer is not.
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(groups: [KeepScreenOnTile(player: player)]),
      ),
    );
    expect(player.keepScreenOn, isFalse);
    await tester.tap(find.byType(Switch));
    await tester.pump();
    expect(player.keepScreenOn, isTrue);
    expect(tester.widget<Switch>(find.byType(Switch)).value, isTrue);
    await tester.pumpWidget(MusicApp(home: page));

    // While the app is open. The queue is saved a moment after it has changed.
    await tester.pump(const Duration(seconds: 2));
    await player.openFile('${stick.path}/2 Two.wav');
    await waitFor(tester, 'the file', () => player.title == '2 Two' && player.playing);
    expect(player.artist, 'Visitors');
    expect(player.track, isNull);
    await waitFor(tester, 'its folder', () => player.queue.length == 3);
    expect(queued(player), ['1 One', '2 Two', '10 Ten']);
    await tester.tap(find.byTooltip('Show the queue'));
    await tester.pump();
    final queue = find.byType(QueuePanel);
    expect(find.descendant(of: queue, matching: find.text('10 Ten')), findsOneWidget);
    await tester.tap(find.byTooltip('Next'));
    await waitFor(tester, 'the next song', () => player.title == '10 Ten');
    await tester.tap(find.byTooltip('Previous'));
    await waitFor(tester, 'the one before', () => player.title == '2 Two');
    await tester.tap(find.byTooltip('Save the queue as a playlist'));
    await waitFor(
      tester,
      'the refusal',
      () => shows('Could not save the queue: None of its songs are in the library'),
    );
    expect(page.model.length, 2);

    // Long enough for the queue to be saved, if it were.
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpWidget(const SizedBox());
    player.dispose();

    // The queue from before is back.
    player = await start();
    await waitFor(tester, 'the old queue', () => player.queue.length == 2);
    expect(queued(player), ['Alpha', 'Bravo']);
    expect(player.playing, isFalse);
    await tester.pumpWidget(const SizedBox());
    player.dispose();

    // The app starts with a file, here one that is in the library.
    player = await start(file: '${music.path}/Bravo.wav');
    await waitFor(tester, 'Bravo', () => player.title == 'Bravo' && player.playing);
    expect(player.track, isNotNull);
    await waitFor(tester, 'its folder', () => queued(player).join(' ') == 'Alpha Bravo');

    // A file that is gone says so.
    await player.openFile('${stick.path}/Gone.wav');
    await waitFor(tester, 'the error', () => player.error?.contains('Gone') ?? false);
    await tester.pumpWidget(const SizedBox());
    player.dispose();
  });
}

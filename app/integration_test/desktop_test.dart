import 'dart:io';

import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/desktop/desktop_page.dart';
import 'package:music_app/src/desktop/desktop_player.dart';
import 'package:music_app/src/desktop/group_grid.dart';
import 'package:music_app/src/desktop/queue_panel.dart';
import 'package:music_app/src/rust/api/firewall.dart';
import 'package:music_app/src/rust/frb_generated.dart';

import 'support.dart';

/// The whole desktop app with the real library and the real player. Only the sound device and the
/// folder dialog are fake.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  bool inGrid(String text) =>
      find.descendant(of: find.byType(GroupGrid), matching: find.text(text)).evaluate().isNotEmpty;

  testWidgets('pick a folder, search it, play it, and follow its changes', (tester) async {
    final dir = await Directory.systemTemp.createTemp('music_app');
    final music = await Directory('${dir.path}/Songs é').create();
    for (final (name, album) in [('Alpha', 'One'), ('Bravo', 'Two'), ('Émigré', 'Two')]) {
      final file = File('${music.path}/$name.wav');
      await file.writeAsBytes(tone(20, artist: 'Testers', album: album));
    }
    final dialogs = FakeDialogs(music.path);
    FileSelectorPlatform.instance = dialogs;

    await RustLib.init();
    final page = await openHome(
      '${dir.path}/data',
      libmpv: Platform.environment['MUSIC_PLAYER_LIBMPV'],
      silent: true,
    );
    final DesktopPlayer player = (page as DesktopPage).player;
    await tester.pumpWidget(MusicApp(home: page));

    await waitFor(tester, 'the first-run page', () => shows('Choose a folder'));
    await tester.tap(find.text('Choose a folder'));
    await waitFor(tester, 'the songs', () => shows('3 songs'));

    // Search, and play the first match with the keyboard.
    await tester.enterText(find.byType(TextField), 'emig');
    await waitFor(tester, 'the match', () => shows('1 song') && shows('Émigré'));
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await waitFor(tester, 'playback', () => player.position > const Duration(milliseconds: 500));
    expect(player.playing, isTrue);
    expect(player.title, 'Émigré');
    await tester.tap(find.byTooltip('Clear search'));
    await waitFor(tester, 'all songs', () => shows('3 songs'));

    // Double click plays, a single click only selects.
    await tester.tap(find.text('Bravo'));
    await tester.pump(const Duration(milliseconds: 100));
    expect(player.title, 'Émigré');
    await tester.tap(find.text('Bravo'));
    await waitFor(tester, 'Bravo', () => player.title == 'Bravo' && player.playing);
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await waitFor(tester, 'the pause', () => !player.playing);

    // Dragging a slider must not take the keyboard away from the list.
    await tester.drag(find.byType(Slider).last, const Offset(-40, 0));
    await tester.pump();
    expect(player.volume, lessThan(100));
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await waitFor(tester, 'the music again', () => player.playing);

    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await waitFor(tester, 'the next song', () => player.title == 'Émigré');

    // An album page, and the queue.
    await tester.tap(find.byTooltip('Show the queue'));
    await tester.pump();
    final queue = find.byType(QueuePanel);
    List<String?> queued() => [for (final item in player.queue) player.queueRow(item)?.title];
    expect(queued(), ['Alpha', 'Bravo', 'Émigré']);
    await tester.tap(find.text('Albums'));
    await waitFor(tester, 'the albums', () => inGrid('One') && inGrid('Two'));
    await tester.tap(find.text('One'));
    await waitFor(tester, 'the album', () => shows('Add to queue') && shows('1 song'));
    await tester.tap(find.text('Add to queue'));
    await waitFor(tester, 'the longer queue', () => player.queue.length == 4);
    expect(queued(), ['Alpha', 'Bravo', 'Émigré', 'Alpha']);
    player.moveInQueue(player.queue.first, 2);
    await waitFor(tester, 'the move', () => queued().join(' ') == 'Bravo Émigré Alpha Alpha');
    await tester.pump();
    final remove = find.descendant(of: queue, matching: find.byTooltip('Remove from the queue'));
    await tester.tap(remove.first);
    await waitFor(tester, 'the removal', () => queued().join(' ') == 'Émigré Alpha Alpha');
    expect(player.title, 'Émigré');

    // Right click, then a way back to the song that is playing.
    await tester.tap(find.text('Artists'));
    await waitFor(tester, 'the artist', () => inGrid('2 albums · 3 songs'));
    await tester.tap(find.descendant(of: find.byType(GroupGrid), matching: find.text('Testers')));
    await waitFor(tester, 'their songs', () => shows('Add to queue') && shows('3 songs'));
    await tester.tap(find.text('Bravo'), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Play next'));
    await waitFor(tester, 'Bravo', () => queued().join(' ') == 'Émigré Bravo Alpha Alpha');
    await tester.tap(find.text('Albums'));
    await waitFor(tester, 'the albums', () => inGrid('One') && inGrid('Two'));
    await tester.tap(find.byTooltip('Show in the list'));
    await waitFor(tester, 'all songs', () => shows('Alpha') && shows('3 songs'));

    // Sharing with phones is off until the user turns it on. `test/sync_test.dart` does the rest.
    await tester.tap(find.text('Phones'));
    await tester.pumpAndSettle();
    expect(shows('Copy as text'), isFalse);
    await tester.tap(find.byType(Switch));
    await waitFor(tester, 'the pairing code', () => shows('Copy as text'));
    await tester.tap(find.byType(Switch));
    await waitFor(tester, 'the end of sharing', () => !shows('Copy as text'));
    await tester.tap(find.text('Close'));
    await tester.pumpAndSettle();

    // Nobody presses anything here: the folder is watched.
    await File('${music.path}/Delta.wav').writeAsBytes(tone(1));
    await waitFor(tester, 'the new song', () => shows('4 songs') && shows('Delta'));

    // A second folder, like a USB drive that is pulled out and comes back.
    final drive = await Directory('${dir.path}/Drive').create();
    await File('${drive.path}/Echo.wav').writeAsBytes(tone(2));
    await File('${drive.path}/Broken.flac').writeAsString('no music');
    dialogs.answer = drive.path;
    await tester.tap(find.byTooltip('Add a folder'));
    await waitFor(tester, 'the drive', () => shows('5 songs') && shows('1 file could not be read'));
    final unplugged = find.byTooltip('The drive with this song is not connected');
    expect(unplugged, findsNothing);
    final away = await drive.rename('${dir.path}/Away');
    await waitFor(tester, 'the empty slot', () => shows('Not connected'));
    expect(shows('5 songs'), isTrue);
    expect(unplugged, findsOneWidget);
    await away.rename(drive.path);
    await waitFor(tester, 'the drive again', () => !shows('Not connected'));
    expect(unplugged, findsNothing);
    await tester.tap(find.byTooltip('More about Folders'));
    await tester.pumpAndSettle();
    expect(shows('Show the scan log'), isTrue);
    await tester.tap(find.text('Scan again'));
    await tester.pumpAndSettle();
    await waitFor(tester, 'the end of the scan', () => !shows('Stop the scan'));
    expect(shows('5 songs'), isTrue);
    await tester.tap(find.byTooltip('Remove from the library. The files stay on your disk.').first);
    await waitFor(tester, 'the first folder', () => shows('4 songs'));

    await tester.tap(find.byTooltip('Remove from the library. The files stay on your disk.'));
    await waitFor(tester, 'the first-run page', () => shows('Choose a folder'));
    expect(music.listSync(), hasLength(4));

    player.toggle().ignore();
    await tester.pumpWidget(const SizedBox());
  });

  // Changes the real firewall, and needs administrator rights to do so without a question.
  testWidgets('let phones through the firewall', (tester) async {
    expect(await allowPhones(), isTrue);
    final access = await firewallAccess();
    expect(access, anyOf(FirewallAccess.open, FirewallAccess.publicNetwork));
  }, skip: !Platform.isWindows || !Platform.environment.containsKey('GITHUB_ACTIONS'));
}

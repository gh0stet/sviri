import 'dart:convert';
import 'dart:io';

import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:music_app/main.dart';
import 'package:music_app/src/desktop/desktop_page.dart';
import 'package:music_app/src/desktop/song_info.dart';
import 'package:music_app/src/desktop/track_table.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/rust/frb_generated.dart';

import 'support.dart';

/// A picture of one pixel. The app does not run in the folder of the code everywhere, so that a file
/// would not be found.
final _cover = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR42mP4v7oLAAThAjUwJ9CMAAAAAElFTkSuQmCC',
);

/// Stands in for all services. Knows one song, which is 40 seconds long.
Future<HttpServer> _services(List<Uri> asked) async {
  final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
  const artist = {
    'name': 'Сигнал',
    'artist': {'id': 'a', 'name': 'Сигнал', 'sort-name': 'Signal'},
  };
  final recording = {
    'title': 'Клетва',
    'length': 40000,
    'artist-credit': [artist],
    'releases': [
      {
        'title': 'Вечен кръг',
        'status': 'Official',
        'date': '1980',
        'artist-credit': [artist],
        'release-group': {'id': 'album', 'primary-type': 'Album'},
        'media': [
          {
            'position': 1,
            'track': [
              {'number': '4'},
            ],
          },
        ],
      },
    ],
  };
  server.listen((request) async {
    asked.add(request.uri);
    final response = request.response;
    switch (request.uri.pathSegments) {
      case ['musicbrainz.org', _, _, 'recording']:
        response.add(
          utf8.encode(
            jsonEncode({
              'recordings': [recording],
            }),
          ),
        );
      case ['musicbrainz.org', _, _, 'artist']:
        response.add(utf8.encode(jsonEncode({'artists': <Object>[]})));
      case ['coverartarchive.org', _, 'album', 'front-500']:
        response.add(_cover);
      default:
        response.statusCode = HttpStatus.notFound;
    }
    await response.close();
  });
  return server;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('missing info is found, filled in and undone', (tester) async {
    await RustLib.init();
    final dir = await Directory.systemTemp.createTemp('music_app');
    final music = await Directory('${dir.path}/Songs').create();
    await File('${music.path}/Signal - Kletva.wav').writeAsBytes(tone(40));
    await File('${music.path}/Nobody - Nothing.wav').writeAsBytes(tone(40));
    FileSelectorPlatform.instance = FakeDialogs(music.path);

    final asked = <Uri>[];
    final server = await _services(asked);
    final page = await openHome(
      '${dir.path}/data',
      libmpv: Platform.environment['MUSIC_PLAYER_LIBMPV'],
      silent: true,
      infoServer: 'http://127.0.0.1:${server.port}',
    );
    final DesktopPage(:LibraryModel model, :SongInfoFinder info) = page as DesktopPage;
    await tester.pumpWidget(MusicApp(home: page));
    await waitFor(tester, 'the start', () => model.loaded && !model.busy);
    await model.library.addFolder(path: music.path);
    await model.rescan();
    await waitFor(tester, 'the songs', () => model.length == 2 && !model.busy);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Songs').first);
    await tester.pumpAndSettle();

    final song = find.descendant(
      of: find.byType(TrackTable),
      matching: find.text('Signal - Kletva'),
    );
    await tester.tap(song, buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Find missing info'));
    await tester.pumpAndSettle();

    // Nobody is asked before the user has agreed.
    expect(shows('Find missing info online?'), isTrue);
    expect(asked, isEmpty);
    await tester.tap(find.text('Turn on'));
    await waitFor(tester, 'the info', () => shows('Fill in 1 song'));
    expect(asked.any((uri) => uri.path.contains('lrclib')), isFalse);

    await tester.tap(find.text('Fill in 1 song'));
    await waitFor(tester, 'the edit', () => shows('Filled in 1'));
    final id = info.filled.single.track;
    final ids = Int64List.fromList([id]);
    var tags = await model.library.readTags(tracks: ids);
    expect((tags.title, tags.artist, tags.album), ('Клетва', 'Сигнал', 'Вечен кръг'));
    expect((tags.year, tags.trackNo, tags.cover?.isNotEmpty), (1980, 4, true));

    await tester.tap(find.text('Filled in 1'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Undo').last);
    await waitFor(tester, 'the undo', () => shows('Filled in 0'));
    tags = await model.library.readTags(tracks: ids);
    expect((tags.title, tags.artist, tags.cover?.isEmpty), ('', '', true));

    // The other song is only looked up when the whole library is.
    final before = asked.length;
    info.setWholeLibrary(true);
    await waitFor(tester, 'the library', () => info.left == 0);
    expect(asked.length, greaterThan(before));

    await server.close(force: true);
  });
}

import 'dart:convert';
import 'dart:io';

import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show ExternalLibrary;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/src/desktop/update_dialog.dart';
import 'package:music_app/src/desktop/updater.dart';
import 'package:music_app/src/rust/api/update.dart';
import 'package:music_app/src/rust/frb_generated.dart';
import 'package:music_app/src/settings.dart';
import 'package:music_app/src/settings/settings_page.dart';
import 'package:music_app/src/settings/updates_group.dart';
import 'package:music_app/src/version.dart';

/// Version 2.0.0 at http://updates.test/setup.exe, which contains "installer". Made with
/// `update-notice sign` and a key that is used nowhere else.
const _key = 'TcjEjoGLjCMxydUk9np3sHtDkNyhcNCyhLAAUmTlo9g=';
const _notice = r'''
{
  "notice": "{\"version\":\"2.0.0\",\"url\":\"http://updates.test/setup.exe\",\"size\":9,\"sha256\":\"9c0d294c05fc1d88d698034609bb81c0c69196327594e4c69d2915c80fd9850c\",\"notes\":\"Faster search\"}",
  "signature": "vkQaKVQ2t8frV4k0Tno5qBO9UFwCZjvu0vaGqjrTczzd4eh9GGt9sDcldiCLF1cKeUxsPFDnE+IjhJ16r3FnDQ=="
}
''';

/// Sends every request to a server in this process.
class _LocalServer extends HttpOverrides {
  _LocalServer(this.port);

  final int port;

  @override
  HttpClient createHttpClient(SecurityContext? context) =>
      super.createHttpClient(context)..findProxy = (_) => 'PROXY 127.0.0.1:$port';
}

/// What happens after the installer was started is tested on Windows by `installer/test.ps1`.
void main() {
  late Directory dir;
  late HttpServer server;
  var installer = '';
  var status = HttpStatus.ok;
  final requests = <HttpRequest>[];
  var quits = 0;

  Updater updater({String version = '1.0.0', List<String> keys = const [_key]}) => Updater(
    Settings.load(dir.path),
    dataDir: dir.path,
    notice: 'http://updates.test/notice.json',
    version: version,
    keys: keys,
    quit: () async => quits++,
  );

  setUpAll(() async {
    final name = Platform.isWindows
        ? 'windows/music_bridge.dll'
        : Platform.isMacOS
        ? 'macos/libmusic_bridge.dylib'
        : 'linux/libmusic_bridge.so';
    await RustLib.init(externalLibrary: ExternalLibrary.open('build/native_assets/$name'));
    dir = await Directory.systemTemp.createTemp('music_update');
    server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    server.listen((request) {
      requests.add(request);
      final body = request.uri.path == '/notice.json' ? _notice : installer;
      request.response
        ..statusCode = status
        ..add(utf8.encode(body))
        ..close();
    });
  });

  setUp(() {
    HttpOverrides.global = _LocalServer(server.port);
    requests.clear();
    status = HttpStatus.ok;
  });

  tearDownAll(() async {
    await server.close(force: true);
    await dir.delete(recursive: true);
  });

  test('the version is the one in pubspec.yaml', () {
    final pubspec = File('pubspec.yaml').readAsStringSync();
    expect(RegExp(r'^version: ([\d.]+)\+', multiLine: true).firstMatch(pubspec)![1], appVersion);
    // The release takes what is new from there.
    expect(File('../CHANGELOG.md').readAsLinesSync(), contains('## $appVersion'));
  });

  test('nothing goes online on its own', () async {
    final it = updater();
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(it.automatic, isFalse);
    expect(requests, isEmpty);
    it.dispose();
  });

  test('finds a newer version and says nothing about the user', () async {
    final it = updater();
    await it.check();
    expect(it.error, isNull);
    expect(it.step, UpdateStep.available);
    expect(it.release!.version, '2.0.0');
    expect(it.release!.notes, 'Faster search');
    final sent = <String>[];
    requests.single.headers.forEach((name, _) => sent.add(name));
    expect(sent.toSet().difference({'host', 'accept-encoding', 'content-length'}), isEmpty);
    it.dispose();
  });

  test('offers no version that is older or the same', () async {
    for (final version in ['2.0.0', '2.0.1']) {
      final it = updater(version: version);
      await it.check();
      expect(it.step, UpdateStep.upToDate);
      expect(it.release, isNull);
      it.dispose();
    }
  });

  test('says in plain words that there is no version yet', () async {
    status = HttpStatus.notFound;
    final it = updater();
    await it.check();
    expect(it.error, 'Could not check for updates: nothing is published there yet');
    it.dispose();
  });

  test('refuses a notice that others have signed', () async {
    final it = updater(keys: const []);
    await it.check();
    expect(it.release, isNull);
    expect(it.error, contains('not signed'));
    it.dispose();
  });

  test('runs only the installer that was signed', () async {
    final it = updater();
    await it.check();
    for (final wrong in ['installeR', 'install', 'installer and more']) {
      installer = wrong;
      await it.install();
      expect(it.step, UpdateStep.available);
      expect(it.error, matches('damaged|too long'), reason: wrong);
    }
    // The right one gets as far as being started, which fails because it is not a program.
    installer = 'installer';
    await it.install();
    expect(it.step, UpdateStep.available);
    expect(it.error, isNot(matches('damaged|too long')));
    expect(quits, 0);
    it.dispose();
  });

  testWidgets('the dialog offers the new version', (tester) async {
    final it = updater()
      ..step = UpdateStep.available
      ..release = const Release(
        version: '2.0.0',
        url: '',
        size: 30000000,
        sha256: '',
        notes: 'Faster search',
      );
    await tester.pumpWidget(MaterialApp(home: UpdateDialog(updater: it)));
    for (final text in ['Music 1.0.0', 'Version 2.0.0 is available.', 'Faster search']) {
      expect(find.text(text), findsOneWidget);
    }
    expect(find.text('Update and restart'), findsOneWidget);
    // The setting is with the others.
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(groups: [UpdatesGroup(updater: it)]),
      ),
    );
    expect(find.text('Version 2.0.0 is available'), findsOneWidget);
    expect(tester.widget<SwitchListTile>(find.byType(SwitchListTile)).value, isFalse);
    it.dispose();
  });
}

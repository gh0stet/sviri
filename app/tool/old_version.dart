import 'dart:io' show File, exit;

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';
import 'package:music_app/src/desktop/settings.dart';
import 'package:music_app/src/desktop/updater.dart';
import 'package:music_app/src/platform.dart';
import 'package:music_app/src/rust/api/library.dart';
import 'package:music_app/src/rust/frb_generated.dart';

/// Stands in for an installed old version in `installer/test.ps1`. It fills the library, and then
/// does without a click what "Update and restart" does, from a server on the same computer.
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const SizedBox());
  await RustLib.init();
  final dataDir = await Platform.dataDir();
  final library = await MusicLibrary.open(dir: '$dataDir/library');
  await library.createPlaylist(name: 'Survives updates', tracks: Int64List(0));
  final updater = Updater(
    Settings.load(dataDir),
    dataDir: dataDir,
    notice: 'http://127.0.0.1:8123/windows-x64.json',
    version: '0.0.1',
    keys: const [String.fromEnvironment('UPDATE_KEY')],
  );
  await updater.check();
  await updater.install();
  if (updater.step == UpdateStep.installing) return;
  File('$dataDir/update-error.txt').writeAsStringSync('${updater.step}: ${updater.error}');
  exit(1);
}

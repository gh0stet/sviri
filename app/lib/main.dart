import 'dart:async';
import 'dart:io' as io;

import 'package:material_ui/material_ui.dart';

import 'src/android_player.dart';
import 'src/desktop/desktop_page.dart';
import 'src/desktop/desktop_player.dart';
import 'src/desktop/desktop_sync.dart';
import 'src/desktop/settings.dart';
import 'src/desktop/updater.dart';
import 'src/home_page.dart';
import 'src/library_model.dart';
import 'src/phone_link.dart';
import 'src/phone_player.dart';
import 'src/platform.dart';
import 'src/rust/api/library.dart';
import 'src/rust/api/player.dart' as rust;
import 'src/rust/api/sync.dart';
import 'src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    await RustLib.init();
    runApp(MusicApp(home: await openHome(await Platform.dataDir())));
  } on Object catch (e) {
    // A window that says what is wrong beats one that never appears.
    runApp(MusicApp(home: StartupError(error: e)));
  }
}

/// Opens the library in [dataDir] and the player, and returns the page that shows them.
Future<Widget> openHome(String dataDir, {String? libmpv, bool silent = false}) async {
  final library = await MusicLibrary.open(dir: '$dataDir/library');
  if (!Platform.isDesktop) {
    final model = LibraryModel(library, dataDir: dataDir);
    final sync = await PhoneSync.open(library_: library, dataDir: dataDir);
    final link = PhoneLink(sync, model);
    final player = PhonePlayer(AndroidPlayer(library), sync, link);
    return HomePage(model: model, player: player, link: link);
  }
  final settings = Settings.load(dataDir);
  final player = DesktopPlayer(
    await rust.DesktopPlayer.open(
      library_: library,
      dataDir: dataDir,
      name: io.Platform.localHostname,
      libmpv: libmpv,
      silent: silent,
    ),
    settings,
  );
  final model = LibraryModel(library, dataDir: dataDir);
  unawaited(model.followFolders());
  Future<void> showChanges() async {
    await model.loadPlaylists();
    await model.reload();
    player.refreshTracks();
  }

  return DesktopPage(
    model: model,
    player: player,
    sync: DesktopSync(
      library,
      settings,
      dataDir: dataDir,
      player: player,
      onLibraryChanged: () => unawaited(showChanges()),
    ),
    updater: Updater.supported ? Updater(settings, dataDir: dataDir) : null,
  );
}

class MusicApp extends StatelessWidget {
  const MusicApp({super.key, required this.home});

  final Widget home;

  @override
  Widget build(BuildContext context) {
    ThemeData theme(Brightness brightness) => ThemeData(
      colorScheme: ColorScheme.fromSeed(seedColor: const Color(0xFF3D6B5C), brightness: brightness),
    );
    return MaterialApp(
      title: 'Music',
      theme: theme(Brightness.light),
      darkTheme: theme(Brightness.dark),
      home: home,
    );
  }
}

class StartupError extends StatelessWidget {
  const StartupError({super.key, required this.error});

  final Object error;

  @override
  Widget build(BuildContext context) => Scaffold(
    body: Center(
      child: Padding(
        padding: const EdgeInsets.all(32),
        child: SelectableText('Music could not start.\n\n$error', textAlign: TextAlign.center),
      ),
    ),
  );
}

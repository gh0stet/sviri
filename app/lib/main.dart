import 'dart:async';
import 'dart:io' as io;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'src/android_player.dart';
import 'src/desktop/desktop_page.dart';
import 'src/desktop/desktop_player.dart';
import 'src/desktop/desktop_sync.dart';
import 'src/desktop/tray.dart';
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
import 'src/settings.dart';
import 'src/settings/appearance_group.dart';

/// [args] is the file to play, if there is one. Only on Linux: the Windows runner plays it before
/// Dart starts, see `rust/src/open_file.rs`.
Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  try {
    await RustLib.init();
    final dataDir = await Platform.dataDir();
    final settings = Settings.load(dataDir);
    runApp(
      MusicApp(
        settings: settings,
        home: await openHome(dataDir, settings: settings, file: args.firstOrNull),
      ),
    );
  } on Object catch (e) {
    // A window that says what is wrong beats one that never appears.
    runApp(MusicApp(home: StartupError(error: e)));
  }
}

/// Opens the library in [dataDir] and the player, and returns the page that shows them.
Future<Widget> openHome(
  String dataDir, {
  Settings? settings,
  String? file,
  String? libmpv,
  bool silent = false,
}) async {
  settings ??= Settings.load(dataDir);
  final library = await MusicLibrary.open(dir: '$dataDir/library');
  if (!Platform.isDesktop) {
    final model = LibraryModel(library, dataDir: dataDir);
    final sync = await PhoneSync.open(library_: library, dataDir: dataDir);
    final link = PhoneLink(sync, model);
    final player = PhonePlayer(AndroidPlayer(library, settings), sync, link);
    return HomePage(model: model, player: player, link: link, settings: settings);
  }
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
  if (file != null) unawaited(player.openFile(io.File(file).absolute.path));
  final model = LibraryModel(library, dataDir: dataDir);
  if (file != null || player.openedWithFile) {
    // Looking through the folders keeps an old disk busy, and the user is waiting for a song.
    Timer(const Duration(seconds: 5), model.followFolders);
  } else {
    unawaited(model.followFolders());
  }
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
    settings: settings,
    tray: Tray.supported ? Tray(player, settings) : null,
    updater: Updater.supported ? Updater(settings, dataDir: dataDir) : null,
  );
}

class MusicApp extends StatelessWidget {
  const MusicApp({super.key, required this.home, this.settings});

  final Widget home;

  /// For the theme. Without them it is the one of the system.
  final Settings? settings;

  static ThemeData _theme(Brightness brightness) => ThemeData(
    colorScheme: ColorScheme.fromSeed(seedColor: const Color(0xFF3D6B5C), brightness: brightness),
  );
  static final _light = _theme(Brightness.light);
  static final _dark = _theme(Brightness.dark);

  @override
  Widget build(BuildContext context) {
    final settings = this.settings;
    return ListenableBuilder(
      listenable: settings ?? const AlwaysStoppedAnimation(null),
      builder: (context, _) => MaterialApp(
        title: 'Music',
        theme: _light,
        darkTheme: _dark,
        themeMode: settings?.get(themeSetting),
        builder: (context, child) => _SystemBars(child: child!),
        home: home,
      ),
    );
  }
}

/// Android colours its bars for the theme of the system, but the app can have another one.
class _SystemBars extends StatelessWidget {
  const _SystemBars({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final icons = theme.brightness == Brightness.dark ? Brightness.light : Brightness.dark;
    final bottom = MediaQuery.viewPaddingOf(context).bottom;
    return AnnotatedRegion(
      value: SystemUiOverlayStyle(
        statusBarColor: Colors.transparent,
        statusBarIconBrightness: icons,
        systemNavigationBarColor: Colors.transparent,
        systemNavigationBarIconBrightness: icons,
        systemNavigationBarContrastEnforced: false,
      ),
      child: Stack(
        children: [
          child,
          // Behind the three buttons. The line for gestures is lower and needs nothing.
          if (bottom >= 40)
            Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              height: bottom,
              child: IgnorePointer(
                child: ColoredBox(color: theme.colorScheme.surface.withValues(alpha: 0.8)),
              ),
            ),
        ],
      ),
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

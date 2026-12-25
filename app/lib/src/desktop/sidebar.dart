import 'dart:io';

import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
import '../theme.dart';
import 'desktop_player.dart';
import 'playlist_menu.dart';
import 'updater.dart';

Future<void> pickFolder(LibraryModel model) async {
  // Null when the user closed the dialog.
  final path = await getDirectoryPath(confirmButtonText: 'Add folder');
  if (path != null) await model.addFolder(path);
}

/// Shows the log in the file manager, from where the user can send it.
Future<void> showScanLog(LibraryModel model) async {
  final log = File(model.library.scanLog());
  await (Platform.isWindows
      ? Process.run('explorer.exe', ['/select,', log.path])
      : Process.run('xdg-open', [log.parent.path]));
}

/// The last part of the path of a library folder, or its letter for a drive such as `D:\`. Also how
/// a `SongFolder.path` starts.
String folderName(String path) =>
    path.split(RegExp(r'[/\\]')).lastWhere((part) => part.isNotEmpty, orElse: () => path);

/// The lists of the library, the playlists, and the folders the library is made of.
class Sidebar extends StatelessWidget {
  const Sidebar({
    super.key,
    required this.model,
    required this.player,
    required this.home,
    required this.settings,
    required this.onHome,
    required this.onShow,
    required this.onPhones,
    required this.onSettings,
    required this.updater,
    required this.onUpdates,
  });

  final LibraryModel model;
  final DesktopPlayer player;

  /// Whether the start page is on screen, and not a list.
  final bool home;

  /// Whether the settings are.
  final bool settings;
  final VoidCallback onHome;
  final VoidCallback onPhones;
  final VoidCallback onSettings;
  final Updater? updater;
  final ValueChanged<Updater> onUpdates;
  final void Function(LibraryView view, {TrackOrder? order, Playlist? playlist, String folder})
  onShow;

  static const _colors = ColorScheme.dark(
    primary: SviriColors.peach,
    onPrimary: SviriColors.deep,
    surface: SviriColors.deep,
    onSurface: SviriColors.onSide,
    onSurfaceVariant: SviriColors.onSideMuted,
    outline: SviriColors.onSideMuted,
    outlineVariant: SviriColors.sideLine,
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    // The same in both themes, so it can't take its colours from the page.
    return Theme(
      data: themeOf(_colors, SviriColors.dark).copyWith(
        tooltipTheme: theme.tooltipTheme,
        listTileTheme: ListTileThemeData(
          dense: true,
          minTileHeight: 36,
          minLeadingWidth: 20,
          horizontalTitleGap: 11,
          contentPadding: const EdgeInsets.symmetric(horizontal: 12),
          iconColor: SviriColors.onSide,
          textColor: SviriColors.onSide,
          selectedColor: SviriColors.peach,
          selectedTileColor: SviriColors.raised,
          titleTextStyle: theme.textTheme.bodyMedium!.copyWith(fontWeight: FontWeight.w500),
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(8)),
        ),
      ),
      child: Material(
        color: SviriColors.deep,
        child: Builder(builder: _content),
      ),
    );
  }

  Widget _content(BuildContext context) {
    final view = home || settings ? null : model.view;
    final songs = view == LibraryView.songs;
    final recent = model.order == TrackOrder.recentlyAdded;
    Widget entry(
      IconData icon,
      String title, {
      required VoidCallback onTap,
      bool selected = false,
      Widget? trailing,
    }) => Padding(
      padding: const EdgeInsets.only(bottom: 2),
      child: ListTile(
        leading: Icon(icon, size: 20),
        title: Text(title, maxLines: 1, overflow: TextOverflow.ellipsis),
        trailing: trailing,
        selected: selected,
        onTap: onTap,
      ),
    );
    const line = Divider(height: 17, indent: 12, endIndent: 12);
    return Padding(
      padding: const EdgeInsets.fromLTRB(12, 20, 12, 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.only(left: 12, bottom: 18),
            child: Image.asset(
              'assets/logo.png',
              height: 36,
              alignment: Alignment.centerLeft,
              semanticLabel: 'Sviri',
            ),
          ),
          entry(Icons.home_outlined, 'Home', selected: home, onTap: onHome),
          entry(
            Icons.music_note_outlined,
            'Songs',
            selected: songs && !recent,
            onTap: () => onShow(LibraryView.songs, order: recent ? TrackOrder.title : model.order),
          ),
          entry(
            Icons.schedule,
            'Recently added',
            selected: songs && recent,
            onTap: () => onShow(LibraryView.songs, order: TrackOrder.recentlyAdded),
          ),
          entry(
            Icons.album_outlined,
            'Albums',
            selected: view == LibraryView.albums,
            onTap: () => onShow(LibraryView.albums),
          ),
          entry(
            Icons.person_outline,
            'Artists',
            selected: view == LibraryView.artists,
            onTap: () => onShow(LibraryView.artists),
          ),
          line,
          Expanded(
            // The highlight of a tile is painted on the nearest material, which has to scroll too.
            child: Material(
              type: MaterialType.transparency,
              child: ListView(
                children: [
                  _Heading(
                    title: 'Playlists',
                    tooltip: 'Add a playlist',
                    onAdd: (position) => showContextMenu(context, position, [
                      menuItem('New playlist', () => newPlaylist(context, model)),
                      menuItem('New smart playlist', () => newSmartPlaylist(context, model)),
                      menuItem('Import M3U', () => importPlaylist(context, model)),
                    ]),
                  ),
                  for (final playlist in model.playlists)
                    GestureDetector(
                      onSecondaryTapUp: (details) => showContextMenu(
                        context,
                        details.globalPosition,
                        playlistMenu(context, model, player, playlist),
                      ),
                      child: entry(
                        playlist.smart ? Icons.auto_awesome_outlined : Icons.queue_music,
                        playlist.name,
                        selected: view == LibraryView.playlist && model.playlist?.id == playlist.id,
                        onTap: () => onShow(LibraryView.playlist, playlist: playlist),
                      ),
                    ),
                  _Heading(
                    title: 'Folders',
                    tooltip: 'Add a folder',
                    onAdd: (_) => pickFolder(model),
                    onMenu: (position) => showContextMenu(context, position, [
                      menuItem('Scan again', model.rescan),
                      menuItem('Show the scan log', () => showScanLog(model)),
                    ]),
                  ),
                  for (final folder in model.folders)
                    _FolderTile(
                      path: folder,
                      unavailable: model.unavailableFolders.contains(folder),
                      selected:
                          view == LibraryView.folder &&
                          model.folder.split('/').first == folderName(folder),
                      onTap: () => onShow(LibraryView.folder, folder: folderName(folder)),
                      onRemove: () => model.removeFolder(folder),
                    ),
                ],
              ),
            ),
          ),
          _Status(model: model),
          line,
          ListenableBuilder(
            listenable: player,
            builder: (context, _) => entry(
              Icons.smartphone,
              'Phones',
              trailing: player.phones.isEmpty
                  ? null
                  : Text(
                      '${player.phones.length} connected',
                      style: const TextStyle(color: SviriColors.peach, fontSize: 12),
                    ),
              onTap: onPhones,
            ),
          ),
          entry(Icons.settings_outlined, 'Settings', selected: settings, onTap: onSettings),
          if (updater case final updater?)
            ListenableBuilder(
              listenable: updater,
              builder: (context, _) => updater.release == null
                  ? const SizedBox.shrink()
                  : entry(
                      Icons.system_update_alt,
                      'Update available',
                      selected: true,
                      onTap: () => onUpdates(updater),
                    ),
            ),
        ],
      ),
    );
  }
}

class _Heading extends StatelessWidget {
  const _Heading({required this.title, required this.tooltip, required this.onAdd, this.onMenu});

  final String title;
  final String tooltip;

  /// Called with the place of the button on the screen.
  final ValueChanged<Offset> onAdd;
  final ValueChanged<Offset>? onMenu;

  Widget _button(IconData icon, String tooltip, ValueChanged<Offset> onPressed) => Builder(
    builder: (context) => IconButton(
      tooltip: tooltip,
      iconSize: 20,
      icon: Icon(icon),
      onPressed: () {
        final button = context.findRenderObject()! as RenderBox;
        onPressed(button.localToGlobal(button.size.bottomLeft(Offset.zero)));
      },
    ),
  );

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(12, 16, 0, 4),
    child: Row(
      children: [
        Expanded(
          child: Text(
            title,
            style: Theme.of(context).textTheme.labelMedium!
                .copyWith(color: SviriColors.onSideMuted),
          ),
        ),
        if (onMenu case final onMenu?) _button(Icons.more_horiz, 'More about $title', onMenu),
        _button(Icons.add, tooltip, onAdd),
      ],
    ),
  );
}

class _FolderTile extends StatelessWidget {
  const _FolderTile({
    required this.path,
    required this.unavailable,
    required this.selected,
    required this.onTap,
    required this.onRemove,
  });

  final String path;
  final bool unavailable;
  final bool selected;
  final VoidCallback onTap;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) => Tooltip(
    message: path,
    waitDuration: const Duration(milliseconds: 500),
    child: ListTile(
      leading: Icon(unavailable ? Icons.folder_off_outlined : Icons.folder_outlined, size: 20),
      title: Text(folderName(path), maxLines: 1, overflow: TextOverflow.ellipsis),
      selected: selected,
      onTap: onTap,
      subtitle: unavailable ? const Text('Not connected') : null,
      trailing: IconButton(
        tooltip: 'Remove from the library. The files stay on your disk.',
        iconSize: 18,
        icon: const Icon(Icons.close),
        onPressed: onRemove,
      ),
    ),
  );
}

class _Status extends StatelessWidget {
  const _Status({required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) {
    final text = [?model.status, ?model.message].join('\n');
    if (text.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.all(12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 8,
        children: [
          if (model.busy) const LinearProgressIndicator(),
          Tooltip(
            message: [
              ...model.unreadable.take(20),
              if (model.unreadable.length > 20) '…',
            ].join('\n'),
            child: Text(
              text,
              maxLines: 6,
              overflow: TextOverflow.ellipsis,
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
          if (model.scanning)
            TextButton(onPressed: model.stopScan, child: const Text('Stop the scan'))
          else if (model.scanStopped)
            TextButton(onPressed: model.rescan, child: const Text('Scan again')),
        ],
      ),
    );
  }
}

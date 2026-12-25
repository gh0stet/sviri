import 'dart:io';

import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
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

/// The lists of the library, the playlists, and the folders the library is made of.
class Sidebar extends StatelessWidget {
  const Sidebar({
    super.key,
    required this.model,
    required this.player,
    required this.onShow,
    required this.onPhones,
    required this.onSettings,
    required this.updater,
    required this.onUpdates,
  });

  final LibraryModel model;
  final DesktopPlayer player;
  final VoidCallback onPhones;
  final VoidCallback onSettings;
  final Updater? updater;
  final ValueChanged<Updater> onUpdates;
  final void Function(LibraryView view, {TrackOrder? order, Playlist? playlist}) onShow;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final songs = model.view == LibraryView.songs;
    final recent = model.order == TrackOrder.recentlyAdded;
    Widget entry(
      IconData icon,
      String title, {
      required bool selected,
      required VoidCallback onTap,
    }) => ListTile(
      leading: Icon(icon),
      title: Text(title),
      selected: selected,
      selectedTileColor: theme.colorScheme.secondaryContainer,
      onTap: onTap,
    );
    return Material(
      color: theme.colorScheme.surfaceContainerLow,
      child: ListTileTheme(
        data: const ListTileThemeData(
          dense: true,
          horizontalTitleGap: 10,
          contentPadding: EdgeInsets.symmetric(horizontal: 12),
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.all(Radius.circular(8))),
        ),
        child: Padding(
          padding: const EdgeInsets.all(8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              entry(
                Icons.library_music_outlined,
                'All songs',
                selected: songs && !recent,
                onTap: () =>
                    onShow(LibraryView.songs, order: recent ? TrackOrder.title : model.order),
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
                selected: model.view == LibraryView.albums,
                onTap: () => onShow(LibraryView.albums),
              ),
              entry(
                Icons.person_outline,
                'Artists',
                selected: model.view == LibraryView.artists,
                onTap: () => onShow(LibraryView.artists),
              ),
              Expanded(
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
                        child: ListTile(
                          leading: Icon(playlist.smart ? Icons.auto_awesome : Icons.queue_music),
                          title: Text(playlist.name, maxLines: 1, overflow: TextOverflow.ellipsis),
                          selected:
                              model.view == LibraryView.playlist &&
                              model.playlist?.id == playlist.id,
                          selectedTileColor: theme.colorScheme.secondaryContainer,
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
                        onRemove: () => model.removeFolder(folder),
                      ),
                  ],
                ),
              ),
              _Status(model: model),
              entry(Icons.smartphone, 'Phones', selected: false, onTap: onPhones),
              entry(Icons.settings_outlined, 'Settings', selected: false, onTap: onSettings),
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
        ),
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
        Expanded(child: Text(title, style: Theme.of(context).textTheme.labelMedium)),
        if (onMenu case final onMenu?) _button(Icons.more_horiz, 'More about $title', onMenu),
        _button(Icons.add, tooltip, onAdd),
      ],
    ),
  );
}

class _FolderTile extends StatelessWidget {
  const _FolderTile({required this.path, required this.unavailable, required this.onRemove});

  final String path;
  final bool unavailable;
  final VoidCallback onRemove;

  /// The last part of the path, or all of it for a drive such as `D:\`.
  String get _name =>
      path.split(RegExp(r'[/\\]')).lastWhere((part) => part.isNotEmpty, orElse: () => path);

  @override
  Widget build(BuildContext context) => Tooltip(
    message: path,
    waitDuration: const Duration(milliseconds: 500),
    child: ListTile(
      leading: Icon(unavailable ? Icons.folder_off_outlined : Icons.folder_outlined),
      title: Text(_name, maxLines: 1, overflow: TextOverflow.ellipsis),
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

import 'package:material_ui/material_ui.dart';

import '../rust/api/discover.dart';
import 'parts.dart';
import 'phone_theme.dart';
import 'song_tile.dart';
import 'songs_page.dart';

/// The folders of both devices.
class FoldersTab extends StatefulWidget {
  const FoldersTab({super.key});

  @override
  State<FoldersTab> createState() => _FoldersTabState();
}

typedef _FoldersData = ({SongsInFolder computer, SongsInFolder phone});

class _FoldersTabState extends LibraryPageState<FoldersTab, _FoldersData> {
  @override
  String get backLabel => 'Folders';

  @override
  Future<_FoldersData?> load() async => (
    computer: await app.library.topFolders(onComputer: true),
    phone: await app.library.topFolders(onComputer: false),
  );

  @override
  Widget build(BuildContext context) =>
      data == null ? const SizedBox.expand() : super.build(context);

  @override
  Widget page(BuildContext context, _FoldersData data) => CustomScrollView(
    slivers: [
      const SliverToBoxAdapter(child: TabHeader(title: 'Folders')),
      ..._device(app.player.computerName, Icons.laptop_rounded, data.computer),
      ..._device('This phone', Icons.smartphone_rounded, data.phone),
      if (app.link.paired && data.computer.folders.isEmpty && data.computer.trackIds.isEmpty)
        const SliverToBoxAdapter(
          child: Padding(
            padding: EdgeInsets.all(20),
            child: Text(
              'The folders of your computer show up here once it has the same version of the app '
              'and both have synced.',
            ),
          ),
        ),
      const SliverToBoxAdapter(child: SizedBox(height: 16)),
    ],
  );

  List<Widget> _device(String name, IconData icon, SongsInFolder inside) => [
    if (inside.folders.isNotEmpty || inside.trackIds.isNotEmpty) ...[
      SliverToBoxAdapter(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(20, 16, 20, 6),
          child: Row(
            spacing: 10,
            children: [
              Icon(icon, size: 19, color: context.colors.primary),
              Expanded(
                child: Semantics(
                  header: true,
                  child: Text(
                    name[0].toUpperCase() + name.substring(1),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 15,
                      fontWeight: FontWeight.w700,
                      color: context.colors.primary,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
      SliverList.list(
        children: [
          for (final folder in inside.folders)
            FolderTile(
              folder: folder,
              onTap: () => app.openPage(FolderPage(folder: folder, from: 'Folders')),
            ),
        ],
      ),
      SongSliver(rows: SongRows(app.library, inside.trackIds), source: name),
    ],
  ];
}

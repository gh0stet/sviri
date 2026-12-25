import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
import 'cards.dart';
import 'parts.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'playlist_cover.dart';
import 'recents.dart';
import 'song_tile.dart';
import 'songs_page.dart';

class HomeTab extends StatefulWidget {
  const HomeTab({super.key});

  @override
  State<HomeTab> createState() => _HomeTabState();
}

typedef _HomeData = ({
  Recents recents,
  List<(Playlist, PlaylistSummary)> playlists,
  SongRows added,
});

class _HomeTabState extends LibraryPageState<HomeTab, _HomeData> {
  static const _played = 12;
  static const _playlists = 12;
  static const _added = 30;

  (int, String?) _seen = (0, null);

  @override
  String get backLabel => 'Home';

  @override
  void initState() {
    super.initState();
    app.player.addListener(_onPlayer);
  }

  @override
  void dispose() {
    app.player.removeListener(_onPlayer);
    super.dispose();
  }

  void _onPlayer() {
    // The second one changes when a playlist is played from.
    final now = (app.player.trackChanges, app.player.playlistPlays.last);
    if (now == _seen) return;
    _seen = now;
    refresh();
  }

  @override
  Future<_HomeData?> load() async {
    final added = await app.library.trackIds(order: TrackOrder.recentlyAdded);
    return (
      recents: await readRecents(app, limit: _played),
      playlists: [
        for (final playlist in (await app.library.playlists()).take(_playlists))
          (
            playlist,
            await playlistSummary(app, await app.library.playlistTracks(playlist: playlist.id)),
          ),
      ],
      added: SongRows(app.library, Int64List.fromList([...added.inner.take(_added)])),
    );
  }

  @override
  Widget build(BuildContext context) =>
      data == null ? const SizedBox.expand() : super.build(context);

  @override
  Widget page(BuildContext context, _HomeData data) => CustomScrollView(
    slivers: [
      SliverToBoxAdapter(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            TabHeader(title: 'Home', keys: () => data.added.ids.inner),
            if (data.recents.items.isNotEmpty) ...[
              SectionTitle(
                'Recently played',
                onViewAll: data.recents.items.length < _played
                    ? null
                    : () => app.openPage(const RecentPage()),
              ),
              CardRow(
                children: [
                  for (final recent in data.recents.items)
                    RecentCard(recent: recent, songs: data.recents.songs),
                ],
              ),
            ],
            SectionTitle('Your playlists', onViewAll: () => app.showTab(PhoneTab.playlists)),
            CardRow(
              children: [
                for (final (playlist, summary) in data.playlists)
                  PlaylistCard(playlist: playlist, summary: summary),
                CoverCard(
                  picture: const _NewPlaylist(),
                  title: 'New playlist',
                  subtitle: '',
                  onTap: () => newPlaylist(app.context, app.model),
                ),
              ],
            ),
            if (data.added.length > 0)
              SectionTitle(
                'Recently added',
                onViewAll: () {
                  app.model.show(LibraryView.songs, order: TrackOrder.recentlyAdded);
                  app.showTab(PhoneTab.library);
                },
              ),
          ],
        ),
      ),
      SongSliver(rows: data.added, source: 'Recently added'),
      const SliverToBoxAdapter(child: SizedBox(height: 16)),
    ],
  );
}

class _NewPlaylist extends StatelessWidget {
  const _NewPlaylist();

  @override
  Widget build(BuildContext context) => Container(
    width: 136,
    height: 136,
    decoration: BoxDecoration(color: context.quietButton, borderRadius: BorderRadius.circular(14)),
    child: Icon(Icons.add, size: 44, color: context.colors.primary),
  );
}

/// All songs and playlists that were played lately.
class RecentPage extends StatefulWidget {
  const RecentPage({super.key});

  @override
  State<RecentPage> createState() => _RecentPageState();
}

class _RecentPageState extends LibraryPageState<RecentPage, Recents> {
  @override
  String get backLabel => 'Home';

  @override
  Future<Recents?> load() => readRecents(app, limit: 100);

  @override
  Widget page(BuildContext context, Recents data) => CustomScrollView(
    slivers: [
      const SliverToBoxAdapter(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            BackHeader(label: 'Home'),
            Padding(
              padding: EdgeInsets.fromLTRB(20, 4, 20, 16),
              child: PageTitle('Recently played'),
            ),
          ],
        ),
      ),
      CardGrid(
        count: data.items.length,
        card: (index, size) => RecentCard(recent: data.items[index], songs: data.songs, size: size),
      ),
    ],
  );
}

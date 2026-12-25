import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../library_model.dart';
import '../rust/api/discover.dart';
import '../rust/api/library.dart';
import 'cards.dart';
import 'parts.dart';
import 'phone_app.dart';
import 'song_tile.dart';
import 'songs_page.dart';

class HomeTab extends StatefulWidget {
  const HomeTab({super.key});

  @override
  State<HomeTab> createState() => _HomeTabState();
}

typedef _HomeData = ({List<Recent> played, SongRows added});

class _HomeTabState extends LibraryPageState<HomeTab, _HomeData> {
  static const _played = 12;
  static const _added = 30;

  int _plays = 0;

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
    if (app.player.trackChanges == _plays) return;
    _plays = app.player.trackChanges;
    refresh();
  }

  @override
  Future<_HomeData?> load() async {
    final added = await app.library.trackIds(order: TrackOrder.recentlyAdded);
    return (
      played: await app.library.recentlyPlayed(limit: _played),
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
            if (data.played.isNotEmpty) ...[
              SectionTitle(
                'Recently played',
                onViewAll: data.played.length < _played
                    ? null
                    : () => app.openPage(const RecentPage()),
              ),
              CardRow(
                children: [
                  for (final recent in data.played) RecentCard(recent: recent, from: 'Home'),
                ],
              ),
            ],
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

/// Everything that was played from lately.
class RecentPage extends StatefulWidget {
  const RecentPage({super.key});

  @override
  State<RecentPage> createState() => _RecentPageState();
}

class _RecentPageState extends LibraryPageState<RecentPage, List<Recent>> {
  @override
  String get backLabel => 'Home';

  @override
  Future<List<Recent>?> load() => app.library.recentlyPlayed(limit: 100);

  @override
  Widget page(BuildContext context, List<Recent> data) => CustomScrollView(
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
        count: data.length,
        card: (index, size) => RecentCard(recent: data[index], from: 'Recently played', size: size),
      ),
    ],
  );
}

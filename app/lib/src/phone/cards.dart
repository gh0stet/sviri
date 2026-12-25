import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../rust/api/discover.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'songs_page.dart';

/// A large cover with a name below it.
class CoverCard extends StatelessWidget {
  const CoverCard({
    super.key,
    required this.cover,
    required this.title,
    required this.subtitle,
    required this.onTap,
    this.size = 136,
  });

  final String? cover;
  final String title;
  final String subtitle;
  final VoidCallback onTap;
  final double size;

  /// Of the two lines below the cover.
  static const textHeight = 50.0;

  @override
  Widget build(BuildContext context) => SizedBox(
    width: size,
    child: InkWell(
      borderRadius: BorderRadius.circular(14),
      onTap: onTap,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Cover(path: cover, size: size, radius: 14),
          const SizedBox(height: 8),
          Text(
            title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(fontSize: 15, height: 1.25, fontWeight: FontWeight.w600),
          ),
          Text(
            subtitle,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(fontSize: 13.5, height: 1.3, color: context.colors.onSurfaceVariant),
          ),
        ],
      ),
    ),
  );
}

/// Cards next to each other that can be scrolled sideways.
class CardRow extends StatelessWidget {
  const CardRow({super.key, required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: 136 + MediaQuery.textScalerOf(context).scale(CoverCard.textHeight),
    child: ListView.separated(
      scrollDirection: Axis.horizontal,
      padding: const EdgeInsets.symmetric(horizontal: 20),
      itemCount: children.length,
      separatorBuilder: (_, _) => const SizedBox(width: 14),
      itemBuilder: (_, index) => children[index],
    ),
  );
}

/// Cards in two columns, or more on a wide screen.
class CardGrid extends StatelessWidget {
  const CardGrid({super.key, required this.count, required this.card});

  final int count;
  final Widget Function(int index, double size) card;

  @override
  Widget build(BuildContext context) {
    final width = MediaQuery.sizeOf(context).width - 40;
    final columns = (width / 220).ceil().clamp(2, 8);
    final size = (width - 14 * (columns - 1)) / columns;
    return SliverPadding(
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 16),
      sliver: SliverGrid.builder(
        gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
          crossAxisCount: columns,
          crossAxisSpacing: 14,
          mainAxisSpacing: 14,
          mainAxisExtent: size + MediaQuery.textScalerOf(context).scale(CoverCard.textHeight),
        ),
        itemCount: count,
        itemBuilder: (_, index) => card(index, size),
      ),
    );
  }
}

/// An album or a folder that was played from.
class RecentCard extends StatelessWidget {
  const RecentCard({super.key, required this.recent, required this.from, this.size = 136});

  final Recent recent;
  final String from;
  final double size;

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    final Recent(:album, :folder) = recent;
    if (album != null) {
      return CoverCard(
        cover: album.cover,
        title: album.title,
        subtitle: album.artist ?? 'Various artists',
        size: size,
        onTap: () => app.openPage(AlbumPage(album: album, from: from)),
      );
    }
    return CoverCard(
      cover: null,
      title: folder!.name,
      subtitle: 'Folder',
      size: size,
      onTap: () => app.openPage(FolderPage(folder: folder, from: from)),
    );
  }
}

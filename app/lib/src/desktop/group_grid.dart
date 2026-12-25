import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../library_model.dart';

/// Albums or artists as covers with a name.
class GroupGrid extends StatelessWidget {
  const GroupGrid({
    super.key,
    required this.groups,
    required this.round,
    required this.onOpen,
    required this.onMenu,
  });

  final List<TrackGroup> groups;

  /// Round pictures, to tell artists from albums.
  final bool round;
  final ValueChanged<TrackGroup> onOpen;
  final void Function(TrackGroup group, Offset position) onMenu;

  @override
  Widget build(BuildContext context) {
    if (groups.isEmpty) {
      return Center(
        child: Text(
          round ? 'None of your songs name an artist' : 'None of your songs name an album',
        ),
      );
    }
    return GridView.builder(
      padding: const EdgeInsets.all(12),
      gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
        maxCrossAxisExtent: 184,
        // The cover, with room for two lines below it.
        childAspectRatio: 0.76,
      ),
      itemCount: groups.length,
      itemBuilder: (_, index) => _GroupTile(
        group: groups[index],
        round: round,
        onOpen: () => onOpen(groups[index]),
        onMenu: (position) => onMenu(groups[index], position),
      ),
    );
  }
}

class _GroupTile extends StatelessWidget {
  const _GroupTile({
    required this.group,
    required this.round,
    required this.onOpen,
    required this.onMenu,
  });

  final TrackGroup group;
  final bool round;
  final VoidCallback onOpen;
  final ValueChanged<Offset> onMenu;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return InkWell(
      borderRadius: BorderRadius.circular(8),
      onTap: onOpen,
      onSecondaryTapUp: (details) => onMenu(details.globalPosition),
      child: Padding(
        padding: const EdgeInsets.all(8),
        child: Column(
          crossAxisAlignment: round ? CrossAxisAlignment.center : CrossAxisAlignment.start,
          children: [
            LayoutBuilder(
              builder: (_, constraints) => ClipRRect(
                borderRadius: BorderRadius.circular(round ? constraints.maxWidth / 2 : 4),
                child: Cover(path: group.cover, size: constraints.maxWidth),
              ),
            ),
            const SizedBox(height: 6),
            Text(group.title, maxLines: 1, overflow: TextOverflow.ellipsis, style: text.titleSmall),
            Text(
              group.subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: text.bodySmall,
            ),
          ],
        ),
      ),
    );
  }
}

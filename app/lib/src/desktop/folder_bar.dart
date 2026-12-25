import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../rust/api/discover.dart';
import '../theme.dart';

/// The way to the folder on screen, with buttons for everything in it.
class FolderBar extends StatelessWidget {
  const FolderBar({
    super.key,
    required this.path,
    required this.onOpen,
    required this.onPlay,
    required this.onEnqueue,
  });

  /// See [SongFolder.path].
  final String path;
  final ValueChanged<String> onOpen;
  final VoidCallback? onPlay;
  final VoidCallback? onEnqueue;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final names = path.split('/');
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 0, 28, 12),
      child: Row(
        spacing: 8,
        children: [
          Expanded(
            child: Align(
              alignment: Alignment.centerLeft,
              child: names.length == 1
                  ? null
                  : SingleChildScrollView(
                      scrollDirection: Axis.horizontal,
                      reverse: true,
                      child: Row(
                        children: [
                          for (final (index, name) in names.indexed) ...[
                            if (index > 0)
                              Icon(Icons.chevron_right, size: 18, color: colors.onSurfaceVariant),
                            TextButton(
                              onPressed: index == names.length - 1
                                  ? null
                                  : () => onOpen(names.take(index + 1).join('/')),
                              child: Text(name),
                            ),
                          ],
                        ],
                      ),
                    ),
            ),
          ),
          FilledButton.icon(
            onPressed: onPlay,
            icon: const Icon(Icons.play_arrow),
            label: const Text('Play'),
          ),
          TextButton(onPressed: onEnqueue, child: const Text('Add to queue')),
        ],
      ),
    );
  }
}

/// The folders inside the one on screen.
class FolderGrid extends StatelessWidget {
  const FolderGrid({super.key, required this.folders, required this.onOpen, required this.onMenu});

  final List<SongFolder> folders;
  final ValueChanged<SongFolder> onOpen;
  final void Function(SongFolder folder, Offset position) onMenu;

  static const _height = 62.0;
  static const _gap = 12.0;

  @override
  Widget build(BuildContext context) => GridView.builder(
    shrinkWrap: true,
    padding: const EdgeInsets.fromLTRB(28, 0, 28, 14),
    gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
      maxCrossAxisExtent: 280,
      mainAxisExtent: _height,
      mainAxisSpacing: _gap,
      crossAxisSpacing: _gap,
    ),
    itemCount: folders.length,
    itemBuilder: (context, index) {
      final folder = folders[index];
      final theme = Theme.of(context);
      return Material(
        color: SviriColors.of(context).panel,
        borderRadius: BorderRadius.circular(10),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: () => onOpen(folder),
          onSecondaryTapUp: (details) => onMenu(folder, details.globalPosition),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 16),
            child: Row(
              spacing: 12,
              children: [
                Icon(Icons.folder_outlined, color: theme.colorScheme.primary),
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        folder.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.titleSmall,
                      ),
                      Text(
                        countSongs(folder.trackCount),
                        maxLines: 1,
                        style: theme.textTheme.bodySmall!.copyWith(
                          color: theme.colorScheme.onSurfaceVariant,
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      );
    },
  );
}

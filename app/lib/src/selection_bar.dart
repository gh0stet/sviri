import 'package:material_ui/material_ui.dart';

import 'song_selection.dart';
import 'star_rating.dart';

/// What can be done with the picked songs. Null leaves an action out.
class SelectionBar extends StatelessWidget {
  const SelectionBar({
    super.key,
    required this.selection,
    required this.onCancel,
    required this.onAdd,
    required this.onSelectAll,
    this.onRate,
    this.onEdit,
    this.onRemove,
    this.onCopy,
    this.onDownload,
  });

  final SongSelection selection;
  final VoidCallback onCancel;
  final VoidCallback onAdd;
  final VoidCallback onSelectAll;
  final ValueChanged<int>? onRate;
  final VoidCallback? onEdit;
  final VoidCallback? onRemove;

  /// To the computer.
  final VoidCallback? onCopy;

  /// To this phone.
  final VoidCallback? onDownload;

  Future<void> _rate(BuildContext context) async {
    final stars = await showDialog<int>(
      context: context,
      builder: (context) => SimpleDialog(
        title: const Text('Rate the selected songs'),
        children: [
          Center(
            child: StarRating(stars: 0, size: 40, onRate: (stars) => Navigator.pop(context, stars)),
          ),
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, 0),
            child: const Text('Remove the ratings'),
          ),
        ],
      ),
    );
    if (stars != null) onRate?.call(stars);
  }

  @override
  Widget build(BuildContext context) {
    final target = selection.target;
    final none = selection.length == 0;
    return Material(
      color: Theme.of(context).colorScheme.secondaryContainer,
      child: Row(
        children: [
          IconButton(tooltip: 'Cancel', icon: const Icon(Icons.close), onPressed: onCancel),
          Expanded(
            child: Text(
              target == null
                  ? '${selection.length} selected'
                  : none
                  ? 'Tap songs for ${target.name}'
                  : '${selection.length} for ${target.name}',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          IconButton(
            tooltip: 'Select all',
            icon: const Icon(Icons.select_all),
            onPressed: onSelectAll,
          ),
          if (target != null)
            TextButton(onPressed: none ? null : onAdd, child: const Text('Add'))
          else ...[
            IconButton(
              tooltip: 'Add to playlist',
              icon: const Icon(Icons.playlist_add),
              onPressed: none ? null : onAdd,
            ),
            if (onRate != null)
              IconButton(
                tooltip: 'Rate',
                icon: const Icon(Icons.star_outline_rounded),
                onPressed: none ? null : () => _rate(context),
              ),
            if (onRemove != null)
              IconButton(
                tooltip: 'Remove from this playlist',
                icon: const Icon(Icons.playlist_remove),
                onPressed: none ? null : onRemove,
              ),
            if (onEdit != null || onCopy != null || onDownload != null)
              PopupMenuButton<VoidCallback>(
                tooltip: 'More',
                enabled: !none,
                onSelected: (action) => action(),
                itemBuilder: (_) => [
                  if (onEdit case final edit?)
                    PopupMenuItem(value: edit, child: const Text('Edit tags')),
                  if (onCopy case final copy?)
                    PopupMenuItem(value: copy, child: const Text('Copy to my computer')),
                  if (onDownload case final download?)
                    PopupMenuItem(value: download, child: const Text('Download to this phone')),
                ],
              ),
          ],
        ],
      ),
    );
  }
}

import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'phone/parts.dart';
import 'phone/phone_theme.dart';
import 'song_selection.dart';
import 'star_rating.dart';
import 'theme.dart';

/// What can be done with the picked songs. Null leaves an action out.
class SelectionBar extends StatelessWidget {
  const SelectionBar({
    super.key,
    required this.selection,
    required this.onQueue,
    required this.onAdd,
    required this.onRate,
    this.onEdit,
    this.onRemove,
    this.onCopy,
    this.onDownload,
  });

  final SongSelection selection;
  final VoidCallback onQueue;

  /// To a playlist.
  final VoidCallback onAdd;
  final ValueChanged<int> onRate;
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
            child: StarRating(stars: 0, size: 44, onRate: (stars) => Navigator.pop(context, stars)),
          ),
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, 0),
            child: const Text('Remove the ratings'),
          ),
        ],
      ),
    );
    if (stars != null) onRate(stars);
  }

  @override
  Widget build(BuildContext context) {
    final none = selection.length == 0;
    if (selection.target case final target?) {
      return Padding(
        padding: const EdgeInsets.all(16),
        child: SizedBox(
          width: double.infinity,
          child: LargeButton(
            label: none
                ? 'Add to ${target.name}'
                : 'Add ${countSongs(selection.length)} to ${target.name}',
            icon: Icons.playlist_add,
            onPressed: none ? null : onAdd,
          ),
        ),
      );
    }
    final more = {
      'Remove from this playlist': ?onRemove,
      'Edit tags': ?onEdit,
      'Copy to my computer': ?onCopy,
    };
    return Padding(
      padding: const EdgeInsets.fromLTRB(10, 8, 10, 12),
      child: Material(
        color: SviriColors.burgundy,
        borderRadius: BorderRadius.circular(18),
        clipBehavior: Clip.antiAlias,
        child: SizedBox(
          height: 74,
          child: Row(
            children: [
              _Action(Icons.queue_music, 'Queue', none ? null : onQueue),
              _Action(Icons.playlist_add, 'Playlist', none ? null : onAdd),
              if (onDownload case final download?)
                _Action(Icons.download_rounded, 'Download', none ? null : download),
              _Action(Icons.star_outline_rounded, 'Rate', none ? null : () => _rate(context)),
              if (more.isNotEmpty)
                Expanded(
                  child: PopupMenuButton<VoidCallback>(
                    tooltip: 'More',
                    enabled: !none,
                    onSelected: (action) => action(),
                    itemBuilder: (_) => [
                      for (final MapEntry(:key, :value) in more.entries)
                        PopupMenuItem(value: value, child: Text(key)),
                    ],
                    child: _ActionLook(Icons.more_horiz, 'More', enabled: !none),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Action extends StatelessWidget {
  const _Action(this.icon, this.label, this.onTap);

  final IconData icon;
  final String label;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => Expanded(
    child: InkWell(
      onTap: onTap,
      child: _ActionLook(icon, label, enabled: onTap != null),
    ),
  );
}

class _ActionLook extends StatelessWidget {
  const _ActionLook(this.icon, this.label, {required this.enabled});

  final IconData icon;
  final String label;
  final bool enabled;

  @override
  Widget build(BuildContext context) => Opacity(
    opacity: enabled ? 1 : 0.45,
    child: Column(
      mainAxisAlignment: MainAxisAlignment.center,
      spacing: 5,
      children: [
        Icon(icon, color: SviriColors.peach),
        Text(
          label,
          maxLines: 1,
          style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w500, color: onBurgundy),
        ),
      ],
    ),
  );
}

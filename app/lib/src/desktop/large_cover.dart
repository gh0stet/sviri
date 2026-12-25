import 'dart:io';
import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import '../theme.dart';
import 'desktop_player.dart';

/// The cover of the current song in its full size. The library keeps only a small copy, so this
/// reads the song itself, and shows the small one until that is done.
class LargeCover extends StatefulWidget {
  const LargeCover({super.key, required this.player, required this.size});

  final DesktopPlayer player;
  final double size;

  @override
  State<LargeCover> createState() => _LargeCoverState();
}

class _LargeCoverState extends State<LargeCover> {
  (int?, String?)? _shown;
  Uint8List? _picture;

  @override
  void initState() {
    super.initState();
    widget.player.addListener(_load);
    _load();
  }

  @override
  void dispose() {
    widget.player.removeListener(_load);
    super.dispose();
  }

  Future<void> _load() async {
    final now = (widget.player.queueItem, widget.player.cover);
    if (now == _shown) return;
    // Songs of an album share a cover. Its picture stays while the next one is read.
    final sameCover = now.$2 == _shown?.$2;
    setState(() {
      _shown = now;
      if (!sameCover) _picture = null;
    });
    Uint8List? picture;
    try {
      picture = await widget.player.picture();
    } on Object {
      // The small copy stays.
    }
    if (mounted && now == _shown && picture != null) setState(() => _picture = picture);
  }

  @override
  Widget build(BuildContext context) {
    final size = widget.size;
    final path = _shown?.$2;
    final Widget none = ColoredBox(
      color: SviriColors.burgundy,
      child: Center(
        child: Icon(Icons.graphic_eq, size: size * 0.4, color: SviriColors.peach),
      ),
    );
    final small = path == null || path.isEmpty
        ? none
        : Image.file(File(path), fit: BoxFit.cover, errorBuilder: (_, _, _) => none);
    final pixels = (size * MediaQuery.devicePixelRatioOf(context)).round();
    return ClipRRect(
      borderRadius: BorderRadius.circular(14),
      child: SizedBox.square(
        dimension: size,
        child: Stack(
          fit: StackFit.expand,
          children: [
            small,
            if (_picture case final picture?)
              Image(
                image: ResizeImage(
                  MemoryImage(picture),
                  width: pixels,
                  height: pixels,
                  policy: ResizeImagePolicy.fit,
                ),
                fit: BoxFit.cover,
                gaplessPlayback: true,
                errorBuilder: (_, _, _) => const SizedBox.shrink(),
              ),
          ],
        ),
      ),
    );
  }
}

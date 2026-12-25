import 'dart:async';
import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import '../motion.dart';
import '../rust/api/library.dart';
import '../theme.dart';

/// The cover of a song in its full size. The small one from the library shows until it is there,
/// which can take a moment if the song is on the computer.
class BigCover extends StatefulWidget {
  const BigCover({
    super.key,
    required this.library,
    required this.track,
    required this.small,
    required this.size,
  });

  final MusicLibrary library;
  final int? track;

  /// Null if the song has no cover.
  final ImageProvider? small;
  final double size;

  @override
  State<BigCover> createState() => _BigCoverState();
}

class _BigCoverState extends State<BigCover> {
  Uint8List? _picture;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void didUpdateWidget(BigCover old) {
    super.didUpdateWidget(old);
    if (old.track == widget.track && (old.small == null) == (widget.small == null)) return;
    _picture = null;
    unawaited(_load());
  }

  Future<void> _load() async {
    final track = widget.track;
    if (track == null || widget.small == null) return;
    Uint8List? picture;
    try {
      picture = await widget.library.picture(track: track);
    } on Object {
      // The small one is good enough.
      return;
    }
    if (mounted && track == widget.track) setState(() => _picture = picture);
  }

  @override
  Widget build(BuildContext context) {
    final size = widget.size;
    final small = widget.small;
    final pixels = (size * MediaQuery.devicePixelRatioOf(context)).round();
    const empty = ColoredBox(
      color: SviriColors.burgundy,
      child: Center(child: Icon(Icons.graphic_eq, size: 120, color: SviriColors.peach)),
    );
    return Swap(
      child: ClipRRect(
        key: ValueKey((widget.track, small == null)),
        borderRadius: BorderRadius.circular(18),
        child: SizedBox.square(
          dimension: size,
          child: small == null
              ? empty
              : Stack(
                  fit: StackFit.expand,
                  children: [
                    Image(
                      image: small,
                      fit: BoxFit.cover,
                      gaplessPlayback: true,
                      errorBuilder: (_, _, _) => empty,
                    ),
                    if (_picture case final picture?)
                      FadeIn(
                        child: Image(
                          // Large enough to fill the square, also if the picture is not one.
                          image: ResizeImage(
                            MemoryImage(picture),
                            width: pixels,
                            height: pixels,
                            policy: ResizeImagePolicy.fit,
                          ),
                          fit: BoxFit.cover,
                          errorBuilder: (_, _, _) => const SizedBox.shrink(),
                        ),
                      ),
                  ],
                ),
        ),
      ),
    );
  }
}

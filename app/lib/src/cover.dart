import 'dart:io';
import 'dart:math';

import 'package:material_ui/material_ui.dart';

import 'theme.dart';

class Cover extends StatelessWidget {
  const Cover({super.key, required this.path, required this.size, this.radius});

  final String? path;
  final double size;

  /// Of the corners. Grows with the size if it is not given.
  final double? radius;

  @override
  Widget build(BuildContext context) {
    return ClipRRect(
      borderRadius: BorderRadius.circular(radius ?? min(size / 6, 14)),
      child: _picture(context),
    );
  }

  Widget _picture(BuildContext context) {
    final placeholder = SizedBox.square(
      dimension: size,
      child: ColoredBox(
        color: SviriColors.burgundy,
        child: Icon(Icons.graphic_eq, size: size / 2, color: SviriColors.peach),
      ),
    );
    final path = this.path;
    if (path == null || path.isEmpty) return placeholder;
    return Image.file(
      File(path),
      width: size,
      height: size,
      fit: BoxFit.cover,
      // Decoding to the drawn size saves memory and upload time on every row.
      cacheWidth: (size * MediaQuery.devicePixelRatioOf(context)).round(),
      frameBuilder: (_, child, frame, _) => frame == null
          ? SizedBox.square(
              dimension: size,
              child: const ColoredBox(color: SviriColors.raised),
            )
          : child,
      errorBuilder: (_, _, _) => placeholder,
    );
  }
}

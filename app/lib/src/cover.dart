import 'dart:io';

import 'package:material_ui/material_ui.dart';

class Cover extends StatelessWidget {
  const Cover({super.key, required this.path, required this.size});

  final String? path;
  final double size;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    final placeholder = SizedBox.square(
      dimension: size,
      child: ColoredBox(
        color: colors.surfaceContainerHighest,
        child: Icon(Icons.music_note, size: size / 2, color: colors.onSurfaceVariant),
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
              child: ColoredBox(color: colors.surfaceContainerHighest),
            )
          : child,
      errorBuilder: (_, _, _) => placeholder,
    );
  }
}

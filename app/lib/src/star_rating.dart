import 'package:material_ui/material_ui.dart';

/// Five stars that can be clicked. Clicking the current rating removes it.
class StarRating extends StatelessWidget {
  const StarRating({
    super.key,
    required this.stars,
    required this.onRate,
    this.size = 18,
    this.showEmpty = true,
  });

  /// 0 when not rated.
  final int stars;
  final ValueChanged<int> onRate;
  final double size;

  /// Whether to draw the outlines of the missing stars. They can be clicked either way.
  final bool showEmpty;

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return Semantics(
      label: stars == 0 ? 'Not rated' : '$stars of 5 stars',
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var star = 1; star <= 5; star++)
            InkResponse(
              canRequestFocus: false,
              radius: size * 0.7,
              onTap: () => onRate(star == stars ? 0 : star),
              child: Icon(
                star <= stars ? Icons.star_rounded : Icons.star_outline_rounded,
                semanticLabel: star == stars ? 'Remove the rating' : 'Rate $star',
                size: size,
                color: star <= stars
                    ? colors.primary
                    : showEmpty
                    ? colors.outline
                    : Colors.transparent,
              ),
            ),
        ],
      ),
    );
  }
}

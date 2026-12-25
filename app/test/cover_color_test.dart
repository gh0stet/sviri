import 'dart:math';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/src/desktop/cover_color.dart';
import 'package:music_app/src/theme.dart';

double contrast(Color a, Color b) {
  final (one, two) = (a.computeLuminance(), b.computeLuminance());
  return (max(one, two) + 0.05) / (min(one, two) + 0.05);
}

void main() {
  test('the colour of a cover is its strongest one, not the average', () {
    List<int> pixels(Color color, int count) => [
      for (var i = 0; i < count; i++) ...[
        (color.r * 255).round(),
        (color.g * 255).round(),
        (color.b * 255).round(),
        255,
      ],
    ];
    const red = Color(0xFFC02020);
    final mostlyGrey = mainColor([...pixels(const Color(0xFF808080), 300), ...pixels(red, 100)]);
    expect(HSVColor.fromColor(mostlyGrey).hue, closeTo(0, 1));
    expect(HSVColor.fromColor(mainColor(pixels(Colors.white, 9))).saturation, 0);
  });

  test('text can be read in every theme and on the colour of every cover', () {
    void check(ThemeData theme, String what) {
      final colors = theme.colorScheme;
      final more = theme.extension<SviriColors>()!;
      for (final (text, back) in [
        (colors.onSurface, colors.surface),
        (colors.onSurfaceVariant, colors.surface),
        (colors.primary, colors.surface),
        (colors.primary, colors.surfaceContainerHighest),
        (colors.onPrimary, colors.primary),
        (colors.onSurface, more.panel),
        (colors.onSurfaceVariant, more.panel),
        (Colors.white, more.playing),
        (Colors.white, more.step),
      ]) {
        expect(contrast(text, back), greaterThan(4.5), reason: '$what: $text on $back');
      }
    }

    for (final brightness in Brightness.values) {
      final base = sviriTheme(brightness);
      check(base, '$brightness');
      for (var hue = 0.0; hue < 360; hue += 15) {
        for (final saturation in [0.0, 0.5, 1.0]) {
          final cover = HSVColor.fromAHSV(1, hue, saturation, 1).toColor();
          check(coverTheme(base, cover), '$brightness with $cover');
        }
      }
    }
  });
}

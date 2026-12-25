import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';

import '../theme.dart';

const _side = 24;

/// The colour that stands out in the picture at [path], or null if it can't be read. A picture
/// without colours gives a grey.
Future<Color?> colorOfCover(String path) async {
  try {
    final buffer = await ui.ImmutableBuffer.fromFilePath(path);
    final codec = await ui.instantiateImageCodecWithSize(
      buffer,
      getTargetSize: (_, _) => const ui.TargetImageSize(width: _side, height: _side),
    );
    final image = (await codec.getNextFrame()).image;
    codec.dispose();
    final pixels = await image.toByteData();
    image.dispose();
    return pixels == null ? null : mainColor(pixels.buffer.asUint8List());
  } on Object {
    // Gone, or damaged.
    return null;
  }
}

/// The average of the most common hue among [rgba], four bytes a pixel. Strong colours count more.
@visibleForTesting
Color mainColor(List<int> rgba) {
  const hues = 12;
  final weights = List.filled(hues, 0.0);
  final sums = List.generate(hues, (_) => [0.0, 0.0, 0.0]);
  var (red, green, blue) = (0.0, 0.0, 0.0);
  for (var i = 0; i < rgba.length; i += 4) {
    final color = Color.fromARGB(255, rgba[i], rgba[i + 1], rgba[i + 2]);
    final hsv = HSVColor.fromColor(color);
    red += color.r;
    green += color.g;
    blue += color.b;
    final weight = hsv.saturation * hsv.value;
    if (weight < 0.08) continue;
    final hue = (hsv.hue / 360 * hues).round() % hues;
    weights[hue] += weight;
    sums[hue][0] += color.r * weight;
    sums[hue][1] += color.g * weight;
    sums[hue][2] += color.b * weight;
  }
  final count = rgba.length / 4;
  Color rgb(double r, double g, double b) => Color.from(alpha: 1, red: r, green: g, blue: b);
  var best = 0;
  for (var hue = 1; hue < hues; hue++) {
    if (weights[hue] > weights[best]) best = hue;
  }
  // A few coloured spots do not make a grey picture colourful.
  if (weights[best] < count * 0.02) return rgb(red / count, green / count, blue / count);
  final [r, g, b] = [for (final sum in sums[best]) sum / weights[best]];
  return rgb(r, g, b);
}

/// The theme of the full screen, on one flat colour that comes from [cover]. As dark or as light as
/// the app itself, so that text is as easy to read as everywhere else.
ThemeData coverTheme(ThemeData base, Color? cover) {
  final dark = base.brightness == Brightness.dark;
  final hsl = HSLColor.fromColor(cover ?? SviriColors.burgundy);
  Color tone(double lightness, double most) =>
      hsl.withLightness(lightness).withSaturation(hsl.saturation.clamp(0, most)).toColor();
  final (back, raised, line) = dark
      ? (tone(0.10, 0.45), tone(0.18, 0.35), tone(0.28, 0.25))
      : (tone(0.95, 0.6), tone(0.88, 0.5), tone(0.80, 0.35));
  final colors = base.colorScheme;
  return themeOf(
    colors.copyWith(
      surface: back,
      surfaceContainerHighest: raised,
      outlineVariant: line,
      onSurfaceVariant: Color.lerp(colors.onSurface, back, 0.28),
      outline: Color.lerp(colors.onSurface, back, 0.45),
    ),
    base.extension<SviriColors>()!.copyWith(
      panel: back,
      playing: dark ? raised : SviriColors.burgundy,
      track: line,
    ),
  );
}

import 'package:material_ui/material_ui.dart';

/// The colours that a [ColorScheme] has no name for.
class SviriColors extends ThemeExtension<SviriColors> {
  const SviriColors({
    required this.panel,
    required this.playing,
    required this.step,
    required this.track,
  });

  /// Behind what is open to the right of the list.
  final Color panel;

  /// Behind the current song in the queue. What is on it is white and [peach] in both themes.
  final Color playing;

  /// The buttons for the previous and the next song. Their icons are white.
  final Color step;

  /// The part of a slider that is still ahead.
  final Color track;

  static const burgundy = Color(0xFF5C0726);
  static const peach = Color(0xFFFFAB8A);

  /// On [peach], and behind the sidebar.
  static const deep = Color(0xFF45031F);
  static const raised = Color(0xFF6E1836);

  // The sidebar is the same in both themes.
  static const onSide = Color(0xFFF6E6E4);
  static const onSideMuted = Color(0xFFD9B3BB);
  static const sideLine = Color(0xFF7A3650);

  static const dark = SviriColors(
    panel: Color(0xFF2D121E),
    playing: raised,
    step: raised,
    track: Color(0xFF4D2F3B),
  );
  static const light = SviriColors(
    panel: Color(0xFFFDEDEA),
    playing: burgundy,
    step: burgundy,
    track: Color(0xFFE9D3CF),
  );

  static SviriColors of(BuildContext context) =>
      Theme.of(context).extension<SviriColors>() ??
      (Theme.of(context).brightness == Brightness.dark ? dark : light);

  @override
  SviriColors copyWith({Color? panel, Color? playing, Color? step, Color? track}) => SviriColors(
    panel: panel ?? this.panel,
    playing: playing ?? this.playing,
    step: step ?? this.step,
    track: track ?? this.track,
  );

  @override
  SviriColors lerp(SviriColors? other, double t) => other == null
      ? this
      : SviriColors(
          panel: Color.lerp(panel, other.panel, t)!,
          playing: Color.lerp(playing, other.playing, t)!,
          step: Color.lerp(step, other.step, t)!,
          track: Color.lerp(track, other.track, t)!,
        );
}

const _dark = ColorScheme(
  brightness: Brightness.dark,
  primary: SviriColors.peach,
  onPrimary: SviriColors.deep,
  primaryContainer: SviriColors.raised,
  onPrimaryContainer: Color(0xFFFDF3EF),
  secondary: SviriColors.peach,
  onSecondary: SviriColors.deep,
  secondaryContainer: Color(0xFF421A2A),
  onSecondaryContainer: Color(0xFFFDF3EF),
  error: Color(0xFFFFB4AB),
  onError: Color(0xFF690005),
  surface: Color(0xFF110E11),
  onSurface: Color(0xFFFDF3EF),
  onSurfaceVariant: Color(0xFFB9ADB3),
  outline: Color(0xFF84757D),
  outlineVariant: Color(0xFF332B31),
  surfaceContainerLowest: Color(0xFF0B090B),
  surfaceContainerLow: Color(0xFF1A1519),
  surfaceContainer: Color(0xFF1E191D),
  surfaceContainerHigh: Color(0xFF241D22),
  surfaceContainerHighest: Color(0xFF2E262C),
  inverseSurface: Color(0xFFFDEDEA),
  onInverseSurface: Color(0xFF240612),
  inversePrimary: SviriColors.burgundy,
  surfaceTint: Colors.transparent,
);

const _light = ColorScheme(
  brightness: Brightness.light,
  primary: SviriColors.burgundy,
  onPrimary: Colors.white,
  primaryContainer: Color(0xFFFEE1D3),
  onPrimaryContainer: SviriColors.burgundy,
  secondary: SviriColors.burgundy,
  onSecondary: Colors.white,
  secondaryContainer: Color(0xFFFEE1D3),
  onSecondaryContainer: Color(0xFF240612),
  error: Color(0xFFBA1A1A),
  onError: Colors.white,
  surface: Color(0xFFFEF9F6),
  onSurface: Color(0xFF240612),
  onSurfaceVariant: Color(0xFF6F5560),
  outline: Color(0xFFA98790),
  outlineVariant: Color(0xFFEFE0DC),
  surfaceContainerLowest: Colors.white,
  surfaceContainerLow: Color(0xFFFDF3EF),
  surfaceContainer: Color(0xFFFDEDEA),
  surfaceContainerHigh: Colors.white,
  surfaceContainerHighest: Color(0xFFFEE1D3),
  inverseSurface: Color(0xFF240612),
  onInverseSurface: Color(0xFFFDEDEA),
  inversePrimary: SviriColors.peach,
  surfaceTint: Colors.transparent,
);

/// How the app looks. The default is the dark one, which is black.
ThemeData sviriTheme(Brightness brightness) {
  final dark = brightness == Brightness.dark;
  return themeOf(dark ? _dark : _light, dark ? SviriColors.dark : SviriColors.light);
}

ThemeData themeOf(ColorScheme colors, SviriColors more) {
  final button = RoundedRectangleBorder(borderRadius: BorderRadius.circular(8));
  return ThemeData(
    colorScheme: colors,
    fontFamily: 'Onest',
    extensions: [more],
    dividerTheme: DividerThemeData(color: colors.outlineVariant, thickness: 1, space: 1),
    filledButtonTheme: FilledButtonThemeData(style: FilledButton.styleFrom(shape: button)),
    textButtonTheme: TextButtonThemeData(style: TextButton.styleFrom(shape: button)),
    outlinedButtonTheme: OutlinedButtonThemeData(style: OutlinedButton.styleFrom(shape: button)),
    popupMenuTheme: PopupMenuThemeData(
      color: colors.surfaceContainerHigh,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(10),
        side: BorderSide(color: colors.outlineVariant),
      ),
    ),
    sliderTheme: SliderThemeData(
      trackHeight: 6,
      activeTrackColor: colors.primary,
      inactiveTrackColor: more.track,
      thumbColor: colors.primary,
      overlayShape: const RoundSliderOverlayShape(overlayRadius: 14),
      thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 7, elevation: 0),
      trackShape: const RoundedRectSliderTrackShape(),
    ),
  );
}

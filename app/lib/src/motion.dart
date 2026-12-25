import 'package:flutter/widgets.dart';

/// How everything in the app moves. Short, and all alike: fast at first, then coming to rest.
abstract final class Motion {
  /// Something that answers a finger, such as a button that is pressed.
  static const short = Duration(milliseconds: 140);

  /// Something that changes in its place, such as an icon, a colour or a tab.
  static const medium = Duration(milliseconds: 240);

  /// Something that moves across the screen, such as a page or a sheet.
  static const long = Duration(milliseconds: 420);

  static const standard = Curves.easeOutCubic;

  /// For long ways. Most of it is done in the first third.
  static const travel = Cubic(0.2, 0.9, 0.1, 1);

  /// For what a finger lets go of. Comes to rest without swinging.
  static final spring = SpringDescription.withDampingRatio(mass: 1, stiffness: 380, ratio: 1);
}

extension MotionContext on BuildContext {
  /// [duration], or none if the user has asked the system for less motion.
  Duration motion(Duration duration) =>
      MediaQuery.disableAnimationsOf(this) ? Duration.zero : duration;

  /// For a sheet that comes from the bottom.
  AnimationStyle get sheetMotion => AnimationStyle(
    curve: Motion.travel,
    reverseCurve: Motion.standard.flipped,
    duration: motion(Motion.long),
    reverseDuration: motion(Motion.medium),
  );
}

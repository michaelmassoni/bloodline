# UniFFI's generated bindings call into the native library through JNA, which finds
# classes and fields by reflection.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class io.github.michaelmassoni.bloodline.core.** { *; }
-dontwarn java.awt.**

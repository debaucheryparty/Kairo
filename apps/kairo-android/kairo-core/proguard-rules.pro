# UniFFI + JNA native bindings
-keep class uniffi.kairo_client_ffi.** { *; }
-keep class com.sun.jna.** { *; }
-dontwarn com.sun.jna.**
-keepclassmembers class * extends com.sun.jna.Structure {
    public <fields>;
}

# Kairo data models, core, and OS classes (including Companion and $serializer)
-keep class dev.kairo.mobile.data.** { *; }
-keep class dev.kairo.mobile.** { *; }
-keep class dev.kairo.os.** { *; }

# ConnectBot terminal emulator (JNI native methods & TerminalEmulator)
-keep class org.connectbot.terminal.** { *; }
-keepclassmembers class org.connectbot.terminal.** {
    native <methods>;
}

# kotlinx.serialization generated serializers and Companion objects
-keepattributes *Annotation*, InnerClasses, Signature
-keep class **$$serializer { *; }
-keep class **$*serializer { *; }
-keepclassmembers class **$Companion {
    kotlinx.serialization.KSerializer serializer(...);
}
-keepclasseswithmembers class * {
    kotlinx.serialization.KSerializer serializer(...);
}

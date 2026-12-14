-keep class uniffi.kairo_client_ffi.** { *; }
-keep class com.sun.jna.** { *; }
-dontwarn com.sun.jna.**
-keepclassmembers class * extends com.sun.jna.Structure {
    public <fields>;
}

-keep class dev.kairo.mobile.** { *; }
-keep class dev.kairo.os.** { *; }

-keep class org.connectbot.terminal.** { *; }
-keepclassmembers class org.connectbot.terminal.** {
    native <methods>;
}

-keepattributes *Annotation*, InnerClasses, Signature
-keep class **$$serializer { *; }
-keep class **$*serializer { *; }
-keepclassmembers class **$Companion {
    kotlinx.serialization.KSerializer serializer(...);
}
-keepclasseswithmembers class * {
    kotlinx.serialization.KSerializer serializer(...);
}

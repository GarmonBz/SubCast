# JNA finds these by name, and so does the Rust library.
-keep class com.sun.jna.** { *; }
-keep class app.subcast.core.** { *; }
-dontwarn java.awt.**

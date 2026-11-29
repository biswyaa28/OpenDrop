# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# Tauri/Wry reach these classes only through JNI, so R8 cannot see the usages
# and would otherwise strip or rename them in a release build (blank WebView).
-keep class app.tauri.** { *; }
-keep class com.opendrop.app.** { *; }

# @JavascriptInterface methods are invoked by name from the WebView bridge.
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}

# Keep annotations and source info so kept members survive and crashes stay
# readable in logcat.
-keepattributes *Annotation*
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile

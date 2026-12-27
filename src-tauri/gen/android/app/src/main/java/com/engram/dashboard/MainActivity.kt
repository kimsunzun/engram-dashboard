package com.engram.dashboard

import android.graphics.Color
import android.os.Bundle
import android.view.View
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.core.graphics.Insets
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Light icons whatever mode the system is in: the bars lie on the dark window background, not on the page.
    val bars = SystemBarStyle.dark(Color.TRANSPARENT)
    enableEdgeToEdge(bars, bars)
    super.onCreate(savedInstanceState)
    backLeavesTheAppRunning()
    padAroundBarsAndKeyboard(findViewById(android.R.id.content))
  }

  // A finished activity leaves a page that never comes back, or ends the process with SIGABRT (measured, S75).
  // The dispatcher asks the newest callback first. Tauri's app plugin adds its own later than this one, so a page that listens for
  // its `back-button` event gets Back before it comes here, and without a listener that plugin passes Back on.
  private fun backLeavesTheAppRunning() {
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        moveTaskToBack(true)
      }
    })
  }

  // The page draws edge to edge from Android 15 on. It is kept clear of the bars, the cutout and the keyboard here, and is told
  // that nothing is left to avoid. The insets are passed on as zero, not consumed: consumed ones keep an old WebView from computing
  // its safe area again (Capacitor's finding).
  private fun padAroundBarsAndKeyboard(content: View) {
    val bars = WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
    val keyboard = WindowInsetsCompat.Type.ime()
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val taken = insets.getInsets(bars or keyboard)
      view.setPadding(taken.left, taken.top, taken.right, taken.bottom)
      WindowInsetsCompat.Builder(insets)
        .setInsets(bars, Insets.NONE)
        .setInsets(keyboard, Insets.NONE)
        .build()
    }
  }
}

package com.engram.dashboard

import android.app.Activity
import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.wifi.WifiManager
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class WatchNetworkArgs {
  lateinit var channel: Channel
}

@InvokeArg
class HoldMulticastArgs {
  var on: Boolean = false
}

// What the phone's link asks of Android (src-tauri/src/mobile/link/android.rs). Both live as long as the process, not the activity.
@TauriPlugin
class PhoneLinkPlugin(activity: Activity) : Plugin(activity) {
  private val app: Context = activity.applicationContext
  private var watching: ConnectivityManager.NetworkCallback? = null

  private val multicast by lazy {
    val wifi = app.getSystemService(Context.WIFI_SERVICE) as WifiManager
    wifi.createMulticastLock("engram-link").apply { setReferenceCounted(false) }
  }

  // Native code cannot see on Android that the network changed. The addresses are part of the word: the same Wi-Fi with a new address is a change.
  @Command
  fun watchNetwork(invoke: Invoke) {
    val channel = invoke.parseArgs(WatchNetworkArgs::class.java).channel
    val networks = app.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    watching?.let { networks.unregisterNetworkCallback(it) }
    val callback = object : ConnectivityManager.NetworkCallback() {
      override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) {
        tell(channel, true, "$network ${properties.linkAddresses}")
      }

      override fun onLost(network: Network) {
        tell(channel, false, "")
      }
    }
    networks.registerDefaultNetworkCallback(callback)
    watching = callback
    // No callback comes while there is no network at all.
    if (networks.activeNetwork == null) tell(channel, false, "")
    invoke.resolve()
  }

  private fun tell(channel: Channel, online: Boolean, which: String) {
    channel.send(JSObject().apply {
      put("online", online)
      put("which", which)
    })
  }

  @Command
  fun holdMulticast(invoke: Invoke) {
    if (invoke.parseArgs(HoldMulticastArgs::class.java).on) multicast.acquire() else multicast.release()
    invoke.resolve()
  }
}

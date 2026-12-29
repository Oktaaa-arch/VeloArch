package com.veloarch.terminal.util

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities

object DnsResolver {
    fun getDnsCsv(context: Context): String {
        return try {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
            val network = cm.activeNetwork
            val caps = if (network != null) cm.getNetworkCapabilities(network) else null
            if (network != null && caps != null && caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)) {
                val props = cm.getLinkProperties(network)
                val servers = props?.dnsServers?.mapNotNull { it.hostAddress?.takeIf { h -> h.isNotBlank() } }.orEmpty()
                if (servers.isNotEmpty()) {
                    return servers.distinct().joinToString(",")
                }
            }
            "1.1.1.1,8.8.8.8"
        } catch (_: Throwable) {
            "1.1.1.1,8.8.8.8"
        }
    }
}

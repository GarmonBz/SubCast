package app.subcast.ui

import androidx.annotation.OptIn
import androidx.compose.runtime.Composable
import androidx.media3.cast.MediaRouteButton
import androidx.media3.common.util.UnstableApi

/** Chooses a Chromecast. This is Google's own button. */
@OptIn(UnstableApi::class)
@Composable
fun CastButton() = MediaRouteButton()

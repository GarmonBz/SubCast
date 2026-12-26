package app.subcast

import android.app.Application

class SubCast : Application() {
    /** Lives as long as the process, so the player and downloads work without a screen. */
    lateinit var model: Model
        private set

    override fun onCreate() {
        super.onCreate()
        model = Model(this)
        Covers.started.countDown()
        lookEveryHour(this)
    }
}

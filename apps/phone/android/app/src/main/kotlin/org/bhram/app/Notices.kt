package org.bhram.app

import android.Manifest
import android.app.*
import android.app.job.*
import android.content.*
import android.content.pm.PackageManager
import android.os.Build
import org.bhram.core.*
import org.bhram.logic.HttpNode
import java.io.File
import kotlin.concurrent.thread

/**
 * Notices while the app is closed, without anybody's push server.
 *
 * - A job asks the person's own node now and then, for payments, a takeover and
 *   coins leaving a vault. Android runs it about every half hour, later when the
 *   phone sleeps or saves power, and never after a "force stop".
 * - Dates that are known already, such as the last moment to settle offline
 *   cash, are alarms and need no internet.
 *
 * What the job reads holds the address and no key.
 */
class Notices(private val app: App) {
    private val prefs = app.getSharedPreferences("notices", Context.MODE_PRIVATE)
    private val list = File(app.noBackupFilesDir, "watch")
    private val center get() = app.getSystemService(NotificationManager::class.java)
    private val alarms get() = app.getSystemService(AlarmManager::class.java)
    private val jobs get() = app.getSystemService(JobScheduler::class.java)
    val dates = object : DateWriter { override fun date(ms: ULong) = org.bhram.app.date(ms) }

    val on get() = prefs.getBoolean("on", false)
    val allowed get() = Build.VERSION.SDK_INT < 33 || app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    fun turn(on: Boolean) {
        prefs.edit().putBoolean("on", on).apply()
        if (on) plan() else { jobs.cancel(JOB); list.delete(); remind(emptyList()) }
    }
    /** Through Tor there is no look from the background: connecting takes
     * longer than the system gives, and the open way must not be used. */
    fun plan() {
        if (!on || app.onion != null) { jobs.cancel(JOB); return }
        if (jobs.getPendingJob(JOB) != null) return
        jobs.schedule(JobInfo.Builder(JOB, ComponentName(app, LookJob::class.java)).setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY).setPeriodic(30 * 60_000L).setPersisted(true).build())
    }
    /** After every look of the open wallet, on its thread. */
    fun keep(w: PhoneWallet) {
        if (!on) return
        try { write(w.watchList()); remind(w.reminders(now(), dates)) } catch (_: PhoneException) { } catch (_: java.io.IOException) { }
    }
    private fun write(text: String) { val f = File(list.path + ".new"); f.writeText(text); if (!f.renameTo(list)) throw java.io.IOException("cannot write") }

    /** One look, away from the main thread. */
    fun look() {
        val node = app.nodeAddress ?: return; val network = app.genesis ?: return
        if (!on || app.onion != null || !list.exists()) return
        try {
            val r = watchLook(HttpNode().apply { address = node; proxy = app.proxy }, network, list.readText(), dates)
            r.notices.forEach(::show); write(r.list)
        } catch (_: PhoneException) { } catch (_: java.io.IOException) { }
    }
    fun show(n: PhoneNotice) {
        if (Build.VERSION.SDK_INT >= 33 && app.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        center.createNotificationChannel(NotificationChannel(CHANNEL, "Your money", NotificationManager.IMPORTANCE_HIGH))
        val open = PendingIntent.getActivity(app, 0, Intent(app, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        // On a locked screen only the title: sums are nobody else's business.
        fun note(text: String) = Notification.Builder(app, CHANNEL).setSmallIcon(R.drawable.notice).setContentTitle(n.title).setContentText(text).setStyle(Notification.BigTextStyle().bigText(text)).setContentIntent(open).setAutoCancel(true)
        center.notify(n.id, 1, note(n.text).setVisibility(Notification.VISIBILITY_PRIVATE).setPublicVersion(note("Open BHRAM to see it.").build()).build())
    }

    // ---- dates ----
    private fun alarm(id: String, title: String, text: String) = PendingIntent.getBroadcast(app, id.hashCode(), Intent(app, Remind::class.java).setAction(id).putExtra("title", title).putExtra("text", text), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    private fun saved(): List<Reminder> = prefs.getStringSet("due", emptySet()).orEmpty().mapNotNull { val p = it.split('\n', limit = 4); if (p.size == 4) p[1].toULongOrNull()?.let { at -> Reminder(at, PhoneNotice(p[0], p[2], p[3])) } else null }
    private fun remind(all: List<Reminder>) {
        val old = saved(); val ids = all.map { it.notice.id }.toSet()
        for (r in old) if (r.notice.id !in ids) alarms.cancel(alarm(r.notice.id, "", ""))
        // The middle of the time that is left moves with every look; the
        // first date that was set stays.
        val kept = all.map { n -> old.find { it.notice.id == n.notice.id } ?: n }
        prefs.edit().putStringSet("due", kept.map { "${it.notice.id}\n${it.atMs}\n${it.notice.title}\n${it.notice.text}" }.toSet()).apply()
        set(kept.filter { n -> old.none { it.notice.id == n.notice.id } })
    }
    private fun set(all: List<Reminder>) { for (r in all) if (r.atMs > now()) alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, r.atMs.toLong(), alarm(r.notice.id, r.notice.title, r.notice.text)) }
    /** A restart of the phone forgets alarms. */
    fun again() { if (on) set(saved()) }

    private companion object { const val JOB = 1; const val CHANNEL = "money" }
}

class LookJob : JobService() {
    override fun onStartJob(p: JobParameters): Boolean { thread(name = "look") { (application as App).notices.look(); jobFinished(p, false) }; return true }
    /** The system wants its time back: the next look tells what is new. */
    override fun onStopJob(p: JobParameters) = false
}
class Remind : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        val n = (c.applicationContext as App).notices
        if (i.action == Intent.ACTION_BOOT_COMPLETED) return n.again()
        val title = i.getStringExtra("title") ?: return; val text = i.getStringExtra("text") ?: return
        if (n.on) n.show(PhoneNotice(i.action ?: return, title, text))
    }
}

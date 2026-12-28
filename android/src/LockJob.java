package dev.obskure.phone;

import android.app.job.*;
import android.content.*;
import java.util.concurrent.*;

public final class LockJob extends JobService {
    static final ExecutorService IO = Executors.newSingleThreadExecutor();
    static void schedule(Context c) {
        JobInfo job = new JobInfo.Builder(1, new ComponentName(c, LockJob.class))
            .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY).setPersisted(true)
            .setOverrideDeadline(15000)
            .setBackoffCriteria(15000, JobInfo.BACKOFF_POLICY_EXPONENTIAL).build();
        c.getSystemService(JobScheduler.class).schedule(job);
    }

    static boolean deliver(Context c) {
        try {
            Store s = Store.read(c);
            if (!s.pending) return true;
            if (s.request(c, Wire.LOCK, null)[0] != Wire.OK) return false;
            Store.update(c, s, null, false);
            return true;
        } catch (Exception e) { return false; }
    }

    @Override public boolean onStartJob(JobParameters job) {
        IO.execute(() -> jobFinished(job, !deliver(this)));
        return true;
    }
    @Override public boolean onStopJob(JobParameters job) { return true; }
}

package dev.obskure.phone;

import android.app.Activity;
import android.app.KeyguardManager;
import android.app.job.JobScheduler;
import android.content.Intent;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.hardware.biometrics.*;
import android.net.Uri;
import android.os.*;
import android.text.*;
import android.view.*;
import android.view.inputmethod.EditorInfo;
import android.widget.*;
import java.io.*;
import java.nio.*;
import java.nio.charset.StandardCharsets;
import java.text.DateFormat;
import java.util.*;
import java.util.concurrent.ExecutorService;
import static dev.obskure.phone.Build.*;

public final class Main extends Activity {
    private final Handler ui = new Handler(Looper.getMainLooper());
    private final ExecutorService io = LockJob.IO;
    private Typeface display, sans, mono;
    private FrameLayout root;
    private LinearLayout page;
    private TextView status, revealed;
    private static final int CAMERA_REQUEST = 1;
    private boolean scanOnResume;
    private Scanner scanner;
    private Invite invite;
    private Button action;
    private Store store;
    private byte[] copyKey;
    private char[] visible;
    private Wire.Vault vault;
    private boolean foreground, detail, checking;
    private int generation, polls;
    private String filter = "";
    private CancellationSignal prompt;
    private final Runnable refresh = this::poll;
    private final Runnable retryLock = this::retryLock;
    private final Runnable conceal = this::hideAfterDelay;
    private String offered;
    private Runnable rebuild;
    private Button revealButton;

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        getWindow().setDecorFitsSystemWindows(false);
        display = Typeface.createFromAsset(getAssets(), "redaction.ttf");
        sans = Typeface.createFromAsset(getAssets(), "sans.ttf");
        mono = Typeface.createFromAsset(getAssets(), "mono.ttf");
        root = new FrameLayout(this);
        root.setBackgroundColor(NIGHT);
        root.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        root.setImportantForContentCapture(View.IMPORTANT_FOR_CONTENT_CAPTURE_NO_EXCLUDE_DESCENDANTS);
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            android.graphics.Insets bars = insets.getInsets(WindowInsets.Type.systemBars() |
                WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
            v.setPadding(bars.left, bars.top, bars.right, bars.bottom);
            return insets;
        });
        setContentView(root);
        gate("");
    }

    @Override protected void onResume() {
        super.onResume();
        foreground = true;
        if (scanOnResume) beginScan();
        if (store != null && store.pending) ui.post(retryLock);
    }

    @Override protected void onPause() {
        foreground = false;
        ui.removeCallbacks(retryLock);
        if (scanner != null || vault != null) lock("");
        super.onPause();
    }

    @Override protected void onStop() {
        if (prompt == null && action != null && !action.isEnabled()) lock("");
        super.onStop();
    }

    @Override protected void onDestroy() {
        generation++;
        ui.removeCallbacksAndMessages(null);
        if (prompt != null) prompt.cancel();
        wipe();
        super.onDestroy();
    }

    @Override public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (!focus && visible != null) list();
    }

    @Override public void onBackPressed() {
        if (scanner != null) lock("");
        else if (detail) list();
        else if (vault != null) lock("");
        else super.onBackPressed();
    }

    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    private GradientDrawable surface(int color) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(color);
        shape.setCornerRadius(dp(12));
        return shape;
    }

    private void screen(boolean scroll) {
        hide();
        detail = false;
        rebuild = null;
        root.removeAllViews();
        action = null;
        page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setPadding(dp(24), dp(18), dp(24), dp(18));
        page.setGravity(Gravity.CENTER_VERTICAL);
        if (scroll) {
            ScrollView container = new ScrollView(this);
            container.setFillViewport(true);
            container.addView(page);
            root.addView(container);
        } else root.addView(page);
    }

    private <T extends View> T add(T view, int top) {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-1, -2);
        lp.topMargin = dp(top);
        page.addView(view, lp);
        return view;
    }

    private TextView text(String value, int size, int color, Typeface type, int margin) {
        TextView label = new TextView(this);
        label.setTextColor(color);
        label.setTextSize(size);
        label.setTypeface(type);
        label.setText(value);
        label.setSaveEnabled(false);
        return add(label, margin);
    }

    private Button button(String label, boolean primary, Runnable run) {
        Button button = new Button(this);
        button.setAllCaps(false);
        button.setText(label);
        button.setTypeface(sans, Typeface.BOLD);
        button.setTextSize(16);
        button.setTextColor(primary ? ON_LIGHT : LIGHT);
        button.setStateListAnimator(null);
        button.setBackground(new android.graphics.drawable.RippleDrawable(
            android.content.res.ColorStateList.valueOf(0x337d7488), surface(primary ? LIGHT : SHELF), null));
        button.setMinHeight(dp(50));
        button.setOnClickListener(v -> run.run());
        return add(button, 12);
    }

    private EditText input(String hint, int type) {
        EditText field = new EditText(this);
        field.setHint(hint);
        field.setSingleLine();
        field.setInputType(type | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        field.setImeOptions(EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        field.setSaveEnabled(false);
        field.setTextColor(BONE);
        field.setHintTextColor(ASH);
        field.setTextSize(16);
        field.setTypeface(sans);
        field.setPadding(dp(16), dp(14), dp(16), dp(14));
        field.setBackground(surface(SHELF));
        return add(field, 12);
    }

    private void gate(String notice) {
        screen(true);
        try { store = Store.read(this); }
        catch (FileNotFoundException empty) { store = null; }
        catch (Exception e) {
            store = null;
            notice = "Copy unreadable. Link again to replace it.";
        }
        ImageView moon = new ImageView(this);
        moon.setImageResource(getApplicationInfo().icon);
        int size = dp(store == null ? 108 : 154);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(size, size);
        lp.gravity = Gravity.CENTER;
        page.addView(moon, lp);
        text("Obskure", 40, BONE, display, 14).setGravity(Gravity.CENTER);
        if (store == null) {
            text("Connect both devices to Tailscale. On your PC, open Settings > Security > Link phone.",
                16, ASH, sans, 14).setGravity(Gravity.CENTER);
        } else if (store.pending) {
            notice = "PC lock pending";
            LockJob.schedule(this);
            ui.removeCallbacks(retryLock);
            ui.postDelayed(retryLock, 3000);
        }
        action = store == null ? button("Scan QR code", true, this::scan)
            : button("Unlock", true, this::authenticate);
        if (store != null) {
            button("Lock now", false, this::both);
            button("Remove this copy", false, this::confirmRemove);
        }
        status = text(notice, 14, ASH, sans, 12);
        status.setGravity(Gravity.CENTER);
        TextView update = text(offered == null ? "Updates  /  " + VERSION : "Update to " + offered, 14, LIGHT, sans, 6);
        update.setMinHeight(dp(48));
        update.setGravity(Gravity.CENTER);
        update.setFocusable(true);
        update.setOnClickListener(v -> download());
    }

    private void download() {
        try { startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(APK))); }
        catch (Exception e) { status.setText("Open GitHub Releases in a browser."); }
    }

    private void confirmRemove() {
        new android.app.AlertDialog.Builder(this)
            .setMessage("Remove the offline copy and link from this phone?")
            .setNegativeButton("Cancel", null)
            .setPositiveButton("Remove", (d, which) -> {
                try {
                    Store.forget(this);
                    getSystemService(JobScheduler.class).cancel(1);
                    lock("Copy removed");
                } catch (Exception e) { status.setText("Could not remove the copy."); }
            }).show();
    }

    private void scan() {
        if (!getSystemService(KeyguardManager.class).isDeviceSecure()) {
            status.setText("Set a screen lock in Android first.");
        } else if (checkSelfPermission(android.Manifest.permission.CAMERA) !=
                android.content.pm.PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{android.Manifest.permission.CAMERA}, CAMERA_REQUEST);
        } else beginScan();
    }

    @Override public void onRequestPermissionsResult(int request, String[] permissions, int[] grants) {
        super.onRequestPermissionsResult(request, permissions, grants);
        if (request != CAMERA_REQUEST || store != null) return;
        if (grants.length == 0 || grants[0] != android.content.pm.PackageManager.PERMISSION_GRANTED) {
            status.setText("Allow camera access in Android settings to scan.");
        } else if (foreground) beginScan();
        else scanOnResume = true;
    }

    private void beginScan() {
        scanOnResume = false;
        if (store != null || scanner != null) return;
        screen(false);
        text("Scan QR code", 34, BONE, display, 0);
        text("Center the code from your PC.", 16, ASH, sans, 8);
        scanner = new Scanner(this, scanned -> {
            stopScanner();
            gate("");
            if (store != null || !foreground) { scanned.close(); return; }
            invite = scanned;
            authenticate();
        }, this::lock);
        LinearLayout.LayoutParams layout = new LinearLayout.LayoutParams(-1, 0, 1);
        layout.gravity = Gravity.CENTER_HORIZONTAL;
        layout.setMargins(0, dp(20), 0, dp(8));
        page.addView(scanner, layout);
        button("Cancel", false, () -> lock(""));
    }

    private void stopScanner() {
        if (scanner != null) scanner.stop();
        scanner = null;
    }

    private void clearInvite() {
        if (invite != null) invite.close();
        invite = null;
    }

    private void authenticate() {
        if (!getSystemService(KeyguardManager.class).isDeviceSecure()) {
            clearInvite();
            status.setText("Set a screen lock in Android first.");
            return;
        }
        ui.removeCallbacks(retryLock);
        action.setEnabled(false);
        status.setText("");
        prompt = new CancellationSignal();
        int id = generation;
        new BiometricPrompt.Builder(this).setTitle("Open Obskure")
            .setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG |
                BiometricManager.Authenticators.DEVICE_CREDENTIAL).build()
            .authenticate(prompt, getMainExecutor(), new BiometricPrompt.AuthenticationCallback() {
                @Override public void onAuthenticationError(int n, CharSequence message) {
                    prompt = null;
                    if (id == generation) { clearInvite(); action.setEnabled(true); ui.post(retryLock); }
                }
                @Override public void onAuthenticationSucceeded(BiometricPrompt.AuthenticationResult result) {
                    prompt = null;
                    if (id == generation) open(id);
                }
            });
    }

    private void open(int id) {
        Store saved = store;
        Invite scanned = invite;
        invite = null;
        status.setText(saved == null ? "Linking..." : "Opening...");
        io.execute(() -> {
            byte[] key = null;
            try {
                Store next;
                if (scanned != null) {
                    byte[] proof = scanned.auth();
                    byte[] response;
                    try { response = Store.request(this, scanned.host, proof, Wire.PAIR, null); }
                    finally { Arrays.fill(proof, (byte) 0); }
                    byte[] secret = scanned.unwrap(response);
                    try {
                        key = Wire.mac(secret, "copy");
                        byte[] auth = Wire.mac(secret, "auth");
                        try {
                            next = Store.link(scanned.host, auth, key, Arrays.copyOfRange(response, 49, response.length));
                        } finally { Arrays.fill(auth, (byte) 0); }
                    } finally { Arrays.fill(secret, (byte) 0); }
                } else {
                    key = saved.unlock();
                    next = saved;
                    if (saved.pending) LockJob.deliver(this);
                }
                Wire.Vault data = new Wire.Vault(key, next.copy);
                if (saved == null) Store.save(this, next);
                byte[] unlocked = key;
                key = null;
                ui.post(() -> {
                    if (id != generation || !foreground) {
                        Arrays.fill(unlocked, (byte) 0);
                        if (id == generation) lock("");
                        return;
                    }
                    store = next;
                    copyKey = unlocked;
                    vault = data;
                    polls = saved == null ? 1 : 0;
                    list();
                    poll();
                });
            } catch (Exception e) {
                ui.post(() -> {
                    if (id == generation) lock(saved == null ? "Check Tailscale. If the PC says linked, unlink first. Scan a fresh code." :
                        "Could not open the copy. Try again or relink.");
                });
            } finally {
                if (scanned != null) scanned.close();
                if (key != null) Arrays.fill(key, (byte) 0);
            }
        });
    }

    private String savedTime() {
        return "Saved " + DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.SHORT).format(new Date(vault.saved));
    }

    private void list() {
        if (vault == null) return;
        screen(false);
        text("Passwords", 34, BONE, display, 0);
        status = text(savedTime(), 14, ASH, sans, 4);
        EditText search = input("Search", InputType.TYPE_CLASS_TEXT);
        search.setText(filter);
        search.setSelection(filter.length());
        ListView list = new ListView(this);
        list.setDivider(null);
        list.setPadding(0, dp(12), 0, dp(12));
        List<Wire.Login> results = new ArrayList<>();
        BaseAdapter adapter = new BaseAdapter() {
            public int getCount() { return results.size(); }
            public Object getItem(int i) { return results.get(i); }
            public long getItemId(int i) { return i; }
            public View getView(int i, View old, ViewGroup parent) {
                Wire.Login row = results.get(i);
                TextView t = old == null ? new TextView(Main.this) : (TextView) old;
                t.setTypeface(sans);
                t.setTextColor(BONE);
                t.setTextSize(18);
                t.setPadding(0, dp(14), 0, dp(14));
                t.setMaxLines(2);
                t.setEllipsize(TextUtils.TruncateAt.END);
                SpannableStringBuilder value = new SpannableStringBuilder(row.title);
                String sub = row.username.isEmpty() ? row.site : row.username;
                if (!sub.isEmpty()) {
                    value.append("\n").append(sub);
                    value.setSpan(new android.text.style.ForegroundColorSpan(ASH), row.title.length(), value.length(), 0);
                    value.setSpan(new android.text.style.RelativeSizeSpan(0.8f), row.title.length(), value.length(), 0);
                }
                t.setText(value);
                return t;
            }
        };
        list.setAdapter(adapter);
        list.setOnItemClickListener((v, row, i, n) -> show(results.get(i)));
        page.addView(list, new LinearLayout.LayoutParams(-1, 0, 1));
        Runnable apply = () -> {
            filter = search.getText().toString();
            String q = filter.toLowerCase(Locale.ROOT);
            results.clear();
            for (Wire.Login item : vault.items) {
                if ((item.title + "\n" + item.site + "\n" + item.username).toLowerCase(Locale.ROOT).contains(q))
                    results.add(item);
            }
            adapter.notifyDataSetChanged();
            status.setText(results.isEmpty() ? (q.isEmpty() ? "No passwords saved" : "No matches") : savedTime());
        };
        search.addTextChangedListener(new TextWatcher() {
            public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            public void onTextChanged(CharSequence s, int start, int before, int count) {}
            public void afterTextChanged(Editable e) { apply.run(); }
        });
        rebuild = apply;
        apply.run();
        if (offered != null) button("Update to " + offered, false, this::download);
        button("Sync now", false, () -> { polls = 0; poll(); });
        button("Lock now", true, this::both);
    }

    private void show(Wire.Login item) {
        screen(true);
        detail = true;
        text(item.title, 34, BONE, display, 0);
        text(item.site, 15, ASH, sans, 6);
        text(item.username, 18, BONE, sans, 20);
        revealed = text("", 19, LIGHT, mono, 22);
        revealed.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        revealed.setMinHeight(dp(50));
        revealButton = button("Show password", true, () -> {
            if (visible != null) { show(item); return; }
            try {
                byte[] plain = Wire.decrypt(copyKey, store.copy);
                try {
                    CharBuffer chars = StandardCharsets.UTF_8.decode(ByteBuffer.wrap(plain, item.offset, item.length));
                    visible = new char[chars.remaining()];
                    chars.get(visible);
                    if (chars.hasArray()) Arrays.fill(chars.array(), '\0');
                } finally { Arrays.fill(plain, (byte) 0); }
                revealed.setText(visible, 0, visible.length);
                revealButton.setText("Hide password");
                ui.postDelayed(conceal, 30000);
            } catch (Exception e) { lock("Could not open the copy."); }
        });
        button("Back", false, this::list);
        button("Lock now", false, this::both);
    }

    private void hideAfterDelay() {
        if (visible != null) list();
    }

    private void hide() {
        ui.removeCallbacks(conceal);
        revealButton = null;
        if (revealed != null) revealed.setText("");
        revealed = null;
        if (visible != null) Arrays.fill(visible, '\0');
        visible = null;
    }

    private void wipe() {
        stopScanner();
        clearInvite();
        hide();
        ui.removeCallbacks(refresh);
        if (copyKey != null) Arrays.fill(copyKey, (byte) 0);
        copyKey = null;
        filter = "";
        vault = null;
        checking = false;
    }

    private void lock(String message) {
        generation++;
        wipe();
        gate(message);
    }

    private void both() {
        Store current = store;
        generation++;
        wipe();
        try {
            Store.update(this, current, null, true);
            gate("PC lock pending");
            retryLock();
        } catch (Exception e) { gate("PC lock could not be queued."); }
    }

    private void retryLock() {
        ui.removeCallbacks(retryLock);
        if (foreground && vault == null && store != null && store.pending && action.isEnabled()) {
            int id = generation;
            io.execute(() -> {
                boolean sent = LockJob.deliver(this);
                ui.post(() -> {
                    if (id != generation || vault != null || !foreground || !action.isEnabled()) return;
                    if (sent) gate("PC locked");
                    else ui.postDelayed(retryLock, 5000);
                });
            });
        }
    }

    private void poll() {
        if (vault == null || checking) return;
        checking = true;
        ui.removeCallbacks(refresh);
        int id = generation;
        boolean version = polls % 120 == 1;
        boolean sync = !detail && polls % 15 == 0;
        polls++;
        if (sync) status.setText("Syncing...");
        Store current = store;
        byte[] key = sync ? copyKey.clone() : null;
        io.execute(() -> {
            try {
                byte[] reply = current.request(this, sync ? Wire.SYNC : version ? Wire.VERSION : Wire.POLL, null);
                if (reply[0] == Wire.LOCK_PHONE) {
                    ui.post(() -> {
                        if (id == generation) lock("Locked from PC");
                        io.execute(() -> {
                            try { current.request(this, Wire.ACK, reply); }
                            catch (Exception ignored) { /* Delivered again on the next connection. */ }
                        });
                    });
                    return;
                }
                if (reply[0] == Wire.RELEASE) {
                    String candidate = new String(reply, 1, reply.length - 1, StandardCharsets.US_ASCII);
                    if (Wire.newer(VERSION, candidate)) ui.post(() -> {
                        if (generation == id && !candidate.equals(offered)) {
                            offered = candidate;
                            if (!detail) list();
                        }
                    });
                }
                if (sync && reply[0] == Wire.COPY) {
                    byte[] copy = Arrays.copyOfRange(reply, 1, reply.length);
                    Wire.Vault data = new Wire.Vault(key, copy);
                    Store.update(this, current, copy, null);
                    Store next = Store.read(this);
                    ui.post(() -> {
                        if (generation != id || detail) return;
                        store = next;
                        vault = data;
                        rebuild.run();
                    });
                } else if (sync) message(id, "PC locked");
            } catch (Exception e) {
                message(id, "Offline");
            } finally {
                if (key != null) Arrays.fill(key, (byte) 0);
                ui.post(() -> {
                    if (id == generation && vault != null) {
                        checking = false;
                        ui.postDelayed(refresh, 1500);
                    }
                });
            }
        });
    }

    private void message(int id, String message) {
        ui.post(() -> {
            if (id == generation && !detail) status.setText(message + "  /  " + savedTime());
        });
    }
}

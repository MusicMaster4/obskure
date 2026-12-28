package dev.obskure.phone;

import android.content.Context;
import android.net.*;
import android.security.keystore.*;
import android.util.AtomicFile;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.security.*;
import java.util.Arrays;
import javax.crypto.*;
import javax.crypto.spec.GCMParameterSpec;

final class Store {
    private static final String AUTH = "phone-lock", COPY = "phone-copy";
    final String host;
    final byte[] wrappedAuth, wrappedCopy, copy;
    final boolean pending;

    Store(String host, byte[] auth, byte[] key, byte[] copy, boolean pending) {
        this.host = host;
        this.wrappedAuth = auth;
        this.wrappedCopy = key;
        this.copy = copy;
        this.pending = pending;
    }

    private static SecretKey deviceKey(String name, boolean create) throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        SecretKey existing = (SecretKey) ks.getKey(name, null);
        if (existing != null || !create) return existing;
        KeyGenerator generator = KeyGenerator.getInstance("AES", "AndroidKeyStore");
        KeyGenParameterSpec.Builder spec = new KeyGenParameterSpec.Builder(name,
            KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
            .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE);
        if (COPY.equals(name)) {
            spec.setUserAuthenticationRequired(true).setUserAuthenticationParameters(30,
                KeyProperties.AUTH_BIOMETRIC_STRONG | KeyProperties.AUTH_DEVICE_CREDENTIAL);
        }
        generator.init(spec.build());
        return generator.generateKey();
    }

    private static byte[] seal(String host, String name, byte[] raw) throws Exception {
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.ENCRYPT_MODE, deviceKey(name, true));
        c.updateAAD(host.getBytes(StandardCharsets.US_ASCII));
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        out.write(c.getIV());
        out.write(c.doFinal(raw));
        return out.toByteArray();
    }

    private byte[] open(String name, byte[] wrapped) throws Exception {
        Cipher c = Cipher.getInstance("AES/GCM/NoPadding");
        c.init(Cipher.DECRYPT_MODE, deviceKey(name, false), new GCMParameterSpec(128, wrapped, 0, 12));
        c.updateAAD(host.getBytes(StandardCharsets.US_ASCII));
        return c.doFinal(wrapped, 12, wrapped.length - 12);
    }

    byte[] unlock() throws Exception { return open(COPY, wrappedCopy); }

    static Store link(String host, byte[] auth, byte[] key, byte[] copy) throws Exception {
        return new Store(host, seal(host, AUTH, auth), seal(host, COPY, key), copy, false);
    }

    static byte[] request(Context ctx, String host, byte[] auth, int op, byte[] ack) throws Exception {
        ConnectivityManager cm = ctx.getSystemService(ConnectivityManager.class);
        NetworkCapabilities caps = cm.getNetworkCapabilities(cm.getActiveNetwork());
        if (caps == null || !caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) throw new IOException();
        return Wire.call(host, auth, op, ack);
    }

    byte[] request(Context ctx, int op, byte[] ack) throws Exception {
        byte[] auth = open(AUTH, wrappedAuth);
        try { return request(ctx, host, auth, op, ack); }
        finally { Arrays.fill(auth, (byte) 0); }
    }

    private static AtomicFile file(Context c) {
        return new AtomicFile(new File(c.getNoBackupFilesDir(), "phone.bin"));
    }

    static synchronized Store read(Context c) throws IOException {
        try (DataInputStream in = new DataInputStream(file(c).openRead())) {
            String host = in.readUTF();
            Wire.address(host);
            boolean pending = in.readBoolean();
            byte[] auth = new byte[60], key = new byte[60];
            in.readFully(auth);
            in.readFully(key);
            int size = in.readInt();
            if (size < 40 || size > Wire.MAX) throw new IOException();
            byte[] copy = new byte[size];
            in.readFully(copy);
            return new Store(host, auth, key, copy, pending);
        }
    }

    static synchronized void save(Context c, Store s) throws IOException {
        AtomicFile f = file(c);
        FileOutputStream stream = f.startWrite();
        try {
            DataOutputStream out = new DataOutputStream(new BufferedOutputStream(stream));
            out.writeUTF(s.host);
            out.writeBoolean(s.pending);
            out.write(s.wrappedAuth);
            out.write(s.wrappedCopy);
            out.writeInt(s.copy.length);
            out.write(s.copy);
            out.flush();
            f.finishWrite(stream);
        } catch (IOException e) {
            f.failWrite(stream);
            throw e;
        }
    }

    static synchronized void update(Context c, Store old, byte[] copy, Boolean pending) throws IOException {
        Store s = read(c);
        if (!MessageDigest.isEqual(old.wrappedAuth, s.wrappedAuth)) throw new IOException();
        save(c, new Store(s.host, s.wrappedAuth, s.wrappedCopy, copy == null ? s.copy : copy,
            pending == null ? s.pending : pending));
    }

    static synchronized void forget(Context c) throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        ks.deleteEntry(AUTH);
        ks.deleteEntry(COPY);
        file(c).delete();
    }
}

package dev.obskure.phone;

import java.io.*;
import java.net.*;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.*;
import javax.crypto.*;
import javax.crypto.spec.*;

// No DNS, HTTP, redirects or generic destinations. See docs/PROTOCOL.md.
final class Wire {
    static final int POLL = 1, SYNC = 2, LOCK = 3, ACK = 4, VERSION = 5, PAIR = 6;
    static final int OK = 0, LOCK_PHONE = 1, COPY = 2, UNAVAILABLE = 3, RELEASE = 4, PAIRED = 5;
    static final int MAX = 16 * 1024 * 1024 + 28;
    private static final SecureRandom RANDOM = new SecureRandom();

    static InetAddress address(String input) throws IOException {
        String[] parts = input.split("\\.", -1);
        if (parts.length != 4) throw new IOException();
        byte[] ip = new byte[4];
        for (int i = 0; i < 4; i++) {
            if (!parts[i].matches("0|[1-9][0-9]{0,2}")) throw new IOException();
            int value = Integer.parseInt(parts[i]);
            if (value > 255) throw new IOException();
            ip[i] = (byte) value;
        }
        if (ip[0] != 100 || (ip[1] & 192) != 64) throw new IOException();
        return InetAddress.getByAddress(ip);
    }

    static byte[] key(CharSequence input) throws IOException {
        if (input.length() != 32) throw new IOException();
        byte[] raw = new byte[20];
        int acc = 0, bits = 0, count = 0;
        for (int i = 0; i < input.length(); i++) {
            char c = input.charAt(i);
            int symbol = "0123456789ABCDEFGHJKMNPQRSTVWXYZ".indexOf(c);
            if (symbol < 0 || count >= raw.length) throw new IOException();
            acc = (acc << 5) | symbol;
            bits += 5;
            if (bits >= 8) {
                bits -= 8;
                raw[count++] = (byte) (acc >>> bits);
            }
        }
        if (count != raw.length || bits != 0) throw new IOException();
        return raw;
    }

    static byte[] mac(byte[] key, String label, byte[]... parts) throws Exception {
        Mac h = Mac.getInstance("HmacSHA256");
        h.init(new SecretKeySpec(key, "HmacSHA256"));
        h.update(label.getBytes(StandardCharsets.US_ASCII));
        for (byte[] part : parts) h.update(part);
        return h.doFinal();
    }

    static byte[] call(String host, byte[] auth, int op, byte[] ack) throws Exception {
        try (Socket socket = new Socket(Proxy.NO_PROXY)) {
            socket.connect(new InetSocketAddress(address(host), 45893), 2500);
            socket.setSoTimeout(4000);
            DataInputStream in = new DataInputStream(socket.getInputStream());
            byte[] challenge = new byte[32], request = new byte[17];
            in.readFully(challenge);
            RANDOM.nextBytes(request);
            request[0] = (byte) op;
            if (op == ACK) System.arraycopy(ack, 1, request, 1, 16);
            OutputStream out = socket.getOutputStream();
            out.write(request);
            out.write(mac(auth, "request", challenge, request));
            int length = in.readInt();
            if (op == PAIR) {
                if (length < 49 + 40 || length > 49 + MAX) throw new IOException();
            } else if (length < 1 || length > MAX + 1) throw new IOException();
            byte[] data = new byte[length], proof = new byte[32];
            in.readFully(data);
            in.readFully(proof);
            if (!MessageDigest.isEqual(proof, mac(auth, "response", challenge, request, data))) throw new IOException();
            if (op == PAIR && data[0] == PAIRED) return data;
            if (data[0] == RELEASE && op == VERSION && length <= 48) return data;
            if (data[0] == LOCK_PHONE && length == 17 || data[0] == COPY && length >= 41 && op == SYNC ||
                (data[0] == OK || data[0] == UNAVAILABLE) && length == 1) return data;
            throw new IOException();
        }
    }

    static boolean newer(String current, String candidate) {
        String pattern = "(0|[1-9][0-9]{0,2})\\.(0|[1-9][0-9]?)\\.(0|[1-9][0-9]?)(-testing\\.[1-9][0-9]{0,2})?";
        if (!candidate.matches(pattern) || !current.matches(pattern) ||
            current.contains("-testing.") != candidate.contains("-testing.")) return false;
        String[] a = current.replace("-testing", "").split("\\.");
        String[] b = candidate.replace("-testing", "").split("\\.");
        for (int i = 0; i < a.length; i++) {
            int difference = Integer.parseInt(b[i]) - Integer.parseInt(a[i]);
            if (difference != 0) return difference > 0;
        }
        return false;
    }

    static byte[] decrypt(byte[] key, byte[] copy) throws Exception {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, new SecretKeySpec(key, "AES"), new GCMParameterSpec(128, copy, 0, 12));
        return cipher.doFinal(copy, 12, copy.length - 12);
    }

    static final class Login {
        String title, username, site;
        int offset, length;
        static String field(ByteBuffer b) throws IOException {
            int size = b.getInt();
            if (size < 0 || size > b.remaining()) throw new IOException();
            String value = new String(b.array(), b.position(), size, StandardCharsets.UTF_8);
            b.position(b.position() + size);
            return value;
        }
    }

    static final class Vault {
        long saved;
        final List<Login> items = new ArrayList<>();
        Vault(byte[] key, byte[] copy) throws Exception {
            byte[] plain = decrypt(key, copy);
            try {
                ByteBuffer b = ByteBuffer.wrap(plain);
                saved = b.getLong();
                int count = b.getInt();
                if (count < 0 || count > b.remaining() / 16) throw new IOException();
                for (int i = 0; i < count; i++) {
                    Login item = new Login();
                    item.title = Login.field(b);
                    item.username = Login.field(b);
                    item.site = Login.field(b);
                    item.length = b.getInt();
                    item.offset = b.position();
                    if (item.length < 0 || item.length > b.remaining()) throw new IOException();
                    b.position(item.offset + item.length);
                    items.add(item);
                }
                if (b.hasRemaining()) throw new IOException();
                items.sort((a, z) -> a.title.compareToIgnoreCase(z.title));
            } finally {
                Arrays.fill(plain, (byte) 0);
            }
        }
    }
}

package dev.obskure.phone;

import com.google.zxing.BarcodeFormat;
import com.google.zxing.common.BitMatrix;
import com.google.zxing.qrcode.QRCodeWriter;
import java.io.IOException;
import java.util.*;
import javax.crypto.AEADBadTagException;

public final class WireTest {
    private static void check(boolean condition) {
        if (!condition) throw new AssertionError();
    }

    private static void qr() throws Exception {
        String token = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
        String prefix = "OBSKURE:LINK:1:";
        String valid = prefix + "100.64.0.1:" + token;
        for (String invalid : new String[]{"https://example.org", "", valid + "0", valid.substring(1),
                valid.substring(0, valid.length() - 1), valid.toLowerCase(Locale.ROOT), valid.replace('Z', 'I'),
                valid.replace('Z', 'x'), valid.replace('Z', ' '), valid.replace(":1:", ":2:"),
                prefix + "127.0.0.1:" + token, prefix + "example.org:" + token, prefix + "100.64.0.1:80:" + token}) {
            try { Invite.parse(invalid); throw new AssertionError(); }
            catch (IOException expected) {}
        }
        BitMatrix image = new QRCodeWriter().encode(valid, BarcodeFormat.QR_CODE, 360, 360);
        byte[] frame = new byte[640 * 480];
        Arrays.fill(frame, (byte) 255);
        check(Invite.scan(frame, 640, 480) == null);
        for (int y = 0; y < 360; y++) for (int x = 0; x < 360; x++)
            if (image.get(x, y)) frame[(60 + x) * 640 + 140 + 359 - y] = 0;
        try (Invite invite = Invite.scan(frame, 640, 480)) {
            check(invite != null && invite.host.equals("100.64.0.1"));
            check(Arrays.equals(invite.auth(), Wire.mac(Wire.key(token), "invite-auth")));
        }
    }

    public static void main(String[] args) throws Exception {
        qr();
        for (String invalid : new String[]{"127.0.0.1", "192.168.1.1", "100.63.255.255",
                "100.128.0.1", "100.100.100.256", "example.org", "100.64.1", "100.064.0.1"}) {
            try { Wire.address(invalid); throw new AssertionError(); }
            catch (IOException expected) {}
        }
        check(Wire.newer("1.0.0", "1.0.1"));
        check(Wire.newer("1.0.2-testing.9", "1.0.2-testing.10"));
        check(!Wire.newer("1.0.1", "1.0.1"));
        check(!Wire.newer("1.0.1", "1.0.0"));
        check(!Wire.newer("1.0.1", "1.0.2-testing.1"));
        check(!Wire.newer("1.0.1-testing.1", "1.0.2"));
        check(!Wire.newer("1.0.1", "1.0.2/other"));
        Wire.address("100.64.0.1");
        Wire.address("100.127.255.254");
        byte[] secret = Wire.key("0".repeat(32));
        check(Arrays.equals(secret, new byte[20]));
        byte[] body = new byte[17];
        body[0] = Wire.SYNC;
        byte[] tag = Wire.mac(Wire.mac(secret, "auth"), "request", new byte[32], body);
        check(Arrays.equals(tag, Base64.getDecoder().decode("m+oXZEOmP+ChtWz0VOu7FZaDLLKFGZII/rTHlKH9d+I=")));
        byte[] key = Wire.mac(secret, "copy");
        byte[] copy = Base64.getDecoder().decode("AAECAwQFBgcICQoL79R7A7Fpwba3hGrvrhHCEZwlfZP8WKnu5A5jFsrCfy6/S0ibX3KV9GYPi9LWp11nXU8pIbBVibHofRPWns+zq4ccjt0tgdUYjNRU");
        Wire.Vault v = new Wire.Vault(key, copy);
        check(v.saved == 123456789 && v.items.size() == 1);
        Wire.Login login = v.items.get(0);
        check(login.site.equals("example.org") && login.length == 9);
        byte[] plain = Wire.decrypt(key, copy);
        check(plain[login.offset] == 't');
        copy[13] ^= 1;
        try { new Wire.Vault(key, copy); throw new AssertionError(); }
        catch (AEADBadTagException expected) {}
    }
}

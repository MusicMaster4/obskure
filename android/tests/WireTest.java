package dev.obskure.phone;

import java.io.IOException;
import java.util.*;
import javax.crypto.AEADBadTagException;

public final class WireTest {
    private static void check(boolean condition) {
        if (!condition) throw new AssertionError();
    }

    public static void main(String[] args) throws Exception {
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
        byte[] secret = Wire.key("0000-0000-0000-0000 0000-0000-0000-0000");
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

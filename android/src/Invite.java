package dev.obskure.phone;

import com.google.zxing.BinaryBitmap;
import com.google.zxing.PlanarYUVLuminanceSource;
import com.google.zxing.ReaderException;
import com.google.zxing.common.HybridBinarizer;
import com.google.zxing.qrcode.QRCodeReader;
import java.io.IOException;
import java.util.Arrays;

// Decode locally. Never dispatch a scanned URI or send the image to another app.
final class Invite implements AutoCloseable {
    private static final String PREFIX = "OBSKURE:LINK:1:";
    final String host;
    private final byte[] token;

    private Invite(String host, byte[] token) {
        this.host = host;
        this.token = token;
    }

    static Invite parse(String text) throws IOException {
        int end = text.length() - 33;
        if (!text.startsWith(PREFIX) || end <= PREFIX.length() || end > PREFIX.length() + 15 ||
                text.charAt(end) != ':') throw new IOException();
        String host = text.substring(PREFIX.length(), end);
        Wire.address(host);
        return new Invite(host, Wire.key(text.substring(end + 1)));
    }

    static Invite scan(byte[] frame, int width, int height) throws IOException {
        int size = Math.min(width, height);
        PlanarYUVLuminanceSource source = new PlanarYUVLuminanceSource(frame, width, height,
            (width - size) / 2, (height - size) / 2, size, size, false);
        try {
            return parse(new QRCodeReader().decode(new BinaryBitmap(new HybridBinarizer(source))).getText());
        } catch (ReaderException e) {
            return null;
        }
    }

    byte[] auth() throws Exception { return Wire.mac(token, "invite-auth"); }

    byte[] unwrap(byte[] response) throws Exception {
        byte[] wrap = Wire.mac(token, "invite-wrap");
        try { return Wire.decrypt(wrap, Arrays.copyOfRange(response, 1, 49)); }
        finally { Arrays.fill(wrap, (byte) 0); }
    }

    @Override public void close() { Arrays.fill(token, (byte) 0); }
}

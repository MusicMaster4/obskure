package dev.obskure.phone;

import android.app.Activity;
import android.graphics.ImageFormat;
import android.graphics.Matrix;
import android.graphics.SurfaceTexture;
import android.hardware.Camera;
import android.os.Handler;
import android.os.HandlerThread;
import android.view.TextureView;
import java.io.IOException;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.function.Consumer;

// Keep camera ownership and decoding on one worker. Only one frame is outstanding.
@SuppressWarnings("deprecation")
final class Scanner extends TextureView implements TextureView.SurfaceTextureListener {
    private final HandlerThread thread = new HandlerThread("QR scanner");
    private final Handler worker;
    private final Consumer<Invite> found;
    private final Consumer<String> failed;
    private final int rotation;
    private volatile boolean stopped;
    private Camera camera;
    private int width, height, orientation;

    Scanner(Activity activity, Consumer<Invite> found, Consumer<String> failed) {
        super(activity);
        this.found = found;
        this.failed = failed;
        rotation = activity.getDisplay().getRotation() * 90;
        thread.start();
        worker = new Handler(thread.getLooper());
        setSurfaceTextureListener(this);
    }

    // Show the same centered square that the decoder reads, in either orientation.
    @Override protected void onMeasure(int widthSpec, int heightSpec) {
        int side = Math.min(MeasureSpec.getSize(widthSpec), MeasureSpec.getSize(heightSpec));
        setMeasuredDimension(side, side);
    }

    @Override public void onSurfaceTextureAvailable(SurfaceTexture surface, int w, int h) {
        worker.post(() -> open(surface));
    }

    private void open(SurfaceTexture surface) {
        if (stopped) return;
        try {
            Camera.CameraInfo info = new Camera.CameraInfo();
            int index = 0;
            for (int i = 0; i < Camera.getNumberOfCameras(); i++) {
                Camera.getCameraInfo(i, info);
                if (info.facing == Camera.CameraInfo.CAMERA_FACING_BACK) { index = i; break; }
            }
            Camera.getCameraInfo(index, info);
            camera = Camera.open(index);
            camera.setErrorCallback((error, c) -> unavailable());
            Camera.Parameters p = camera.getParameters();
            Camera.Size size = p.getSupportedPreviewSizes().stream()
                .min(Comparator.comparingInt(s -> Math.abs(s.width - 1280) + Math.abs(s.height - 720))).get();
            width = size.width;
            height = size.height;
            p.setPreviewSize(width, height);
            p.setPreviewFormat(ImageFormat.NV21);
            List<String> focus = p.getSupportedFocusModes();
            if (focus.contains(Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE))
                p.setFocusMode(Camera.Parameters.FOCUS_MODE_CONTINUOUS_PICTURE);
            else if (focus.contains(Camera.Parameters.FOCUS_MODE_CONTINUOUS_VIDEO))
                p.setFocusMode(Camera.Parameters.FOCUS_MODE_CONTINUOUS_VIDEO);
            camera.setParameters(p);
            boolean mirror = info.facing == Camera.CameraInfo.CAMERA_FACING_FRONT;
            orientation = (360 + (mirror ? -info.orientation : info.orientation) - rotation) % 360;
            camera.setDisplayOrientation(orientation);
            camera.setPreviewTexture(surface);
            post(this::fit);
            camera.startPreview();
            capture();
        } catch (IOException | RuntimeException e) { unavailable(); }
    }

    private void fit() {
        if (stopped || width == 0 || getHeight() == 0 || getWidth() == 0) return;
        float ratio = orientation % 180 == 0 ? (float) width / height : (float) height / width;
        float scale = ratio * getHeight() / getWidth();
        Matrix matrix = new Matrix();
        matrix.setScale(Math.max(scale, 1), Math.max(1 / scale, 1), getWidth() / 2f, getHeight() / 2f);
        setTransform(matrix);
    }

    private void capture() {
        if (stopped) return;
        try { camera.setOneShotPreviewCallback(this::decode); }
        catch (RuntimeException e) { unavailable(); }
    }

    private void decode(byte[] frame, Camera source) {
        if (stopped) return;
        if (frame == null) { unavailable(); return; }
        try {
            Invite invite = Invite.scan(frame, width, height);
            if (invite == null) worker.postDelayed(this::capture, 120);
            else getContext().getMainExecutor().execute(() -> {
                if (stopped) invite.close();
                else found.accept(invite);
            });
        } catch (IOException e) {
            post(() -> { if (!stopped) failed.accept("Scan the QR code in Link phone on your PC."); });
        } catch (RuntimeException e) { unavailable(); }
        finally { Arrays.fill(frame, (byte) 0); }
    }

    private void unavailable() {
        post(() -> { if (!stopped) failed.accept("Camera unavailable. Try again."); });
    }

    void stop() {
        if (stopped) return;
        stopped = true;
        worker.post(() -> {
            if (camera != null) camera.release();
            thread.quitSafely();
        });
    }

    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture surface) {
        stop();
        return true;
    }
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture surface, int w, int h) { fit(); }
    @Override public void onSurfaceTextureUpdated(SurfaceTexture surface) {}
}

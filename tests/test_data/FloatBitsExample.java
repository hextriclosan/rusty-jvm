package samples.javacore.floatbits;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.Random;

/**
 * The float that has given bits (Float.intBitsToFloat), and what of the JDK goes by it: the
 * neighbours of a float, a float read from a stream and from a buffer, a random float.
 */
public class FloatBitsExample {

    static void say(String what, Object told) {
        System.out.println(what + ": " + told);
    }

    public static void main(String[] args) throws Exception {
        // 1. the float of the bits
        int[] bits = {
            0, 0x80000000, 0x3f800000, 0xbfc00000, 0x7f800000, 0xff800000, 0x7fc00000, 1, 0x007fffff, 0x00800000,
            0x7f7fffff, 0x40490fdb,
        };
        StringBuilder floats = new StringBuilder();
        for (int pattern : bits) {
            floats.append(Float.intBitsToFloat(pattern)).append(' ');
        }
        say("of the bits", floats.toString().trim());

        // 2. the bits come back as they went in, those of a NaN with bits of its own too
        int[] kept = {0x7fc12345, 0xffc00001, 0x80000001, 0x12345678, 0xcafebabe};
        StringBuilder back = new StringBuilder();
        for (int pattern : kept) {
            back.append(Integer.toHexString(Float.floatToRawIntBits(Float.intBitsToFloat(pattern)))).append(' ');
        }
        say("there and back", back.toString().trim());
        say("a NaN is one whatever its bits", Float.isNaN(Float.intBitsToFloat(0x7fc12345)) + " "
                + Integer.toHexString(Float.floatToIntBits(Float.intBitsToFloat(0x7fc12345))));
        int same = 0;
        int state = 0x9E3779B9;
        for (int round = 0; round < 1000; round++) {
            state ^= state << 13;
            state ^= state >>> 17;
            state ^= state << 5;
            float made = Float.intBitsToFloat(state);
            if (Float.isNaN(made) || Float.floatToRawIntBits(made) == state) {
                same++;
            }
        }
        say("of a thousand patterns, the same there and back", same);

        // 3. what the JDK does with it
        say("the neighbours of one", Math.nextUp(1.0f) + " " + Math.nextDown(1.0f) + " " + Math.nextAfter(1.0f, 2.0)
                + " " + Math.ulp(1.0f));
        say("at the ends", Math.nextUp(Float.MAX_VALUE) + " " + Math.nextUp(0.0f) + " " + Math.nextDown(0.0f) + " "
                + Math.ulp(Float.MAX_VALUE));
        say("scaled and signed", Math.scalb(1.5f, 3) + " " + Math.scalb(1.0f, -149) + " " + Math.copySign(2.5f, -0.0f)
                + " " + Math.signum(-3.0f) + " " + Math.getExponent(1024.5f));
        say("of sixteen bits", Float.float16ToFloat((short) 0x3c00) + " " + Float.float16ToFloat((short) 0xc000) + " "
                + Float.float16ToFloat((short) 0x7c00) + " " + Integer.toHexString(Float.floatToFloat16(1.5f)));
        say("the least and the greatest", Math.min(-0.0f, 0.0f) + " " + Math.max(-0.0f, 0.0f) + " "
                + Math.min(Float.NaN, 1.0f));
        say("random", new Random(1).nextFloat() + " " + new Random(42).nextFloat());

        // 4. a float out of bytes
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        try (DataOutputStream out = new DataOutputStream(bytes)) {
            out.writeFloat(1.5f);
            out.writeFloat(-0.0f);
            out.writeFloat(Float.NaN);
            out.writeFloat(3.4028235E38f);
        }
        try (DataInputStream in = new DataInputStream(new ByteArrayInputStream(bytes.toByteArray()))) {
            say("read from a stream", in.readFloat() + " " + in.readFloat() + " " + in.readFloat() + " " + in.readFloat());
        }
        ByteBuffer buffer = ByteBuffer.allocate(16);
        buffer.putFloat(0, 2.5f).putFloat(5, -1.25f);
        buffer.order(ByteOrder.LITTLE_ENDIAN).putFloat(9, 7.75f);
        say("read from a buffer", buffer.getFloat(9) + " " + buffer.order(ByteOrder.BIG_ENDIAN).getFloat(0) + " "
                + buffer.getFloat(5) + " " + buffer.asFloatBuffer().get(0));
        say("parsed and printed", Float.parseFloat("1.17549435E-38") + " " + Float.valueOf("0x1.8p1") + " "
                + Float.toHexString(1.5f) + " " + Float.intBitsToFloat(0x7f800000) + " " + (double) Float.intBitsToFloat(1));
    }
}

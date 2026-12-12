package samples.system.encoding;

import java.nio.charset.Charset;

public class EncodingProperties {
    public static void main(String[] args) {
        for (String key : new String[] {"native.encoding", "sun.jnu.encoding", "stdin.encoding", "stdout.encoding", "stderr.encoding"}) {
            String encoding = System.getProperty(key);
            // the streams are made with these, so each has to name a charset
            boolean supported = encoding != null && Charset.isSupported(encoding);
            System.out.println(key + "=" + encoding + ", supported=" + supported);
        }
        System.out.println("System.out=" + System.out.charset());
        System.out.println("System.err=" + System.err.charset());
    }
}

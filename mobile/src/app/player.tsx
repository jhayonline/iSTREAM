import { useEvent } from "expo";
import { router, useLocalSearchParams } from "expo-router";
import { useVideoPlayer, VideoView } from "expo-video";
import { X } from "lucide-react-native";
import { ActivityIndicator, Pressable, Text, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { Button } from "@/components/state";
import { colors, space } from "@/theme";

export default function PlayerScreen() {
  const { url, title } = useLocalSearchParams<{ url: string; title?: string }>();
  const insets = useSafeAreaInsets();
  const hls = url.includes(".m3u8") || url.includes("m3u8-proxy");
  const player = useVideoPlayer(
    { uri: url, contentType: hls ? "hls" : "auto", metadata: { title: title ?? "iSTREAM" } },
    (created) => {
      created.staysActiveInBackground = false;
      created.play();
    },
  );
  const { status, error } = useEvent(player, "statusChange", { status: player.status });

  return (
    <View style={{ flex: 1, backgroundColor: "#000" }}>
      <VideoView
        player={player}
        style={{ flex: 1 }}
        contentFit="contain"
        nativeControls
        allowsPictureInPicture
        fullscreenOptions={{ enable: true }}
      />
      {status === "loading" ? (
        <View pointerEvents="none" style={{ position: "absolute", top: 0, right: 0, bottom: 0, left: 0, alignItems: "center", justifyContent: "center" }}>
          <ActivityIndicator color={colors.accent} size="large" />
        </View>
      ) : null}
      {status === "error" ? (
        <View
          style={{
            position: "absolute",
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
            alignItems: "center",
            justifyContent: "center",
            gap: space.md,
            padding: space.xl,
            backgroundColor: "rgba(0,0,0,0.85)",
          }}
        >
          <Text style={{ color: colors.fg, fontSize: 18, fontWeight: "800", textAlign: "center" }}>
            This stream won't play
          </Text>
          <Text selectable style={{ color: colors.dim, fontSize: 14, lineHeight: 20, textAlign: "center" }}>
            {error?.message || "The source didn't send a playable video."} Go back and pick another one.
          </Text>
          <Button label="Pick another stream" onPress={() => router.back()} />
        </View>
      ) : null}
      <Pressable
        accessibilityRole="button"
        accessibilityLabel="Close player"
        onPress={() => router.back()}
        hitSlop={10}
        style={{
          position: "absolute",
          top: insets.top + space.sm,
          left: Math.max(insets.left, space.lg),
          width: 40,
          height: 40,
          borderRadius: 20,
          alignItems: "center",
          justifyContent: "center",
          backgroundColor: "rgba(13,11,18,0.7)",
        }}
      >
        <X size={20} color={colors.fg} />
      </Pressable>
    </View>
  );
}

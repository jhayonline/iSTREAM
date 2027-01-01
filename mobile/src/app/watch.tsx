import { useQuery } from "@tanstack/react-query";
import { Image } from "expo-image";
import { LinearGradient } from "expo-linear-gradient";
import { router, useLocalSearchParams } from "expo-router";
import { Minus, Play, Plus } from "lucide-react-native";
import { useState } from "react";
import { Pressable, ScrollView, Text, useWindowDimensions, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";

import { Button, Loading, Notice } from "@/components/state";
import { matchStreams, titleStreams, type Stream } from "@/lib/api";
import { useServerUrl } from "@/lib/server";
import { colors, radius, space } from "@/theme";

type Params = {
  source: "moviebox" | "tmdb" | "livetv";
  id: string;
  title: string;
  path?: string;
  series?: string;
  poster?: string;
  backdrop?: string;
  year?: string;
  rating?: string;
  overview?: string;
};

function Stepper({ label, value, onChange }: { label: string; value: number; onChange: (next: number) => void }) {
  const button = (by: number, icon: React.ReactNode, name: string) => (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={name}
      disabled={value + by < 1}
      onPress={() => onChange(value + by)}
      hitSlop={6}
      style={({ pressed }) => ({
        width: 44,
        height: 44,
        alignItems: "center",
        justifyContent: "center",
        opacity: value + by < 1 ? 0.3 : pressed ? 0.6 : 1,
      })}
    >
      {icon}
    </Pressable>
  );
  return (
    <View style={{ flex: 1, gap: space.sm }}>
      <Text style={{ color: colors.dim, fontSize: 14, fontWeight: "600" }}>{label}</Text>
      <View
        style={{
          flexDirection: "row",
          alignItems: "center",
          borderRadius: radius.lg,
          borderCurve: "continuous",
          borderWidth: 1,
          borderColor: colors.line,
          backgroundColor: colors.raised,
          padding: 4,
        }}
      >
        {button(-1, <Minus size={18} color={colors.fg} />, `Previous ${label.toLowerCase()}`)}
        <Text
          style={{ flex: 1, textAlign: "center", color: colors.fg, fontSize: 22, fontWeight: "800", fontVariant: ["tabular-nums"] }}
        >
          {value}
        </Text>
        {button(1, <Plus size={18} color={colors.fg} />, `Next ${label.toLowerCase()}`)}
      </View>
    </View>
  );
}

function StreamRow({ stream, title }: { stream: Stream; title: string }) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={`Play from ${stream.provider}, ${stream.quality}`}
      onPress={() => router.push({ pathname: "/player", params: { url: stream.url, title } })}
      style={({ pressed }) => ({
        flexDirection: "row",
        alignItems: "center",
        gap: space.md,
        minHeight: 60,
        paddingHorizontal: space.lg,
        paddingVertical: space.md,
        borderRadius: radius.lg,
        borderCurve: "continuous",
        borderWidth: 1,
        borderColor: colors.line,
        backgroundColor: pressed ? colors.raised : colors.panel,
      })}
    >
      <View
        style={{ width: 36, height: 36, borderRadius: 18, alignItems: "center", justifyContent: "center", backgroundColor: colors.accent }}
      >
        <Play size={14} color={colors.ink} fill={colors.ink} />
      </View>
      <View style={{ flex: 1, gap: 2 }}>
        <Text style={{ color: colors.fg, fontSize: 16, fontWeight: "700" }} numberOfLines={1}>
          {stream.provider}
        </Text>
        {stream.note ? (
          <Text style={{ color: colors.dim, fontSize: 13 }} numberOfLines={1}>
            {stream.note}
          </Text>
        ) : null}
      </View>
      <View style={{ paddingHorizontal: 8, paddingVertical: 3, borderRadius: 6, backgroundColor: colors.raised }}>
        <Text style={{ color: colors.fg, fontSize: 12, fontWeight: "700" }}>{stream.quality}</Text>
      </View>
    </Pressable>
  );
}

export default function WatchScreen() {
  const params = useLocalSearchParams<Params>();
  const { width } = useWindowDimensions();
  const insets = useSafeAreaInsets();
  const server = useServerUrl();
  const live = params.source === "livetv";
  const series = params.series === "1";
  const [season, setSeason] = useState(1);
  const [episode, setEpisode] = useState(1);
  // Series wait for the viewer to pick an episode; films and matches look straight away.
  const [asked, setAsked] = useState<{ season: number; episode: number } | null>(series ? null : { season: 0, episode: 0 });

  const streams = useQuery({
    queryKey: ["streams", server, params.source, params.id, asked?.season, asked?.episode],
    queryFn: () =>
      live
        ? matchStreams(params.id)
        : titleStreams(
            { source: params.source as "moviebox" | "tmdb", id: params.id, path: params.path ?? "", series },
            asked!.season,
            asked!.episode,
          ),
    enabled: asked !== null,
    staleTime: 2 * 60 * 1000,
    retry: 0,
  });

  const art = params.backdrop || params.poster;
  const facts = [params.year, live ? "Live" : series ? "Series" : "Film", params.rating ? `${params.rating} rating` : ""]
    .filter(Boolean)
    .join("   ");
  const label = series && asked ? `Season ${asked.season}, episode ${asked.episode}` : "";

  return (
    <ScrollView
      style={{ flex: 1, backgroundColor: colors.ink }}
      contentContainerStyle={{ paddingBottom: insets.bottom + space.xxl }}
    >
      {art ? (
        <View style={{ width, height: Math.round(width * 0.62), backgroundColor: colors.panel }}>
          <Image source={art} style={{ flex: 1 }} contentFit="cover" transition={200} />
          <LinearGradient
            colors={["rgba(13,11,18,0.6)", "rgba(13,11,18,0)", colors.ink]}
            locations={[0, 0.4, 1]}
            style={{ position: "absolute", top: 0, right: 0, bottom: 0, left: 0 }}
          />
        </View>
      ) : (
        <View style={{ height: insets.top + 56 }} />
      )}

      <View style={{ paddingHorizontal: space.lg, gap: space.lg, marginTop: art ? -space.xl : 0 }}>
        <View style={{ gap: space.sm }}>
          <Text selectable style={{ color: colors.fg, fontSize: 28, lineHeight: 33, fontWeight: "800" }}>
            {params.title}
          </Text>
          <Text style={{ color: colors.dim, fontSize: 14 }}>{facts}</Text>
          {params.overview ? (
            <Text style={{ color: colors.dim, fontSize: 15, lineHeight: 22 }} numberOfLines={live ? 2 : 5}>
              {params.overview}
            </Text>
          ) : null}
        </View>

        {series ? (
          <View style={{ gap: space.lg }}>
            <View style={{ flexDirection: "row", gap: space.md }}>
              <Stepper label="Season" value={season} onChange={setSeason} />
              <Stepper label="Episode" value={episode} onChange={setEpisode} />
            </View>
            <Button label="Find streams" onPress={() => setAsked({ season, episode })} />
          </View>
        ) : null}

        {asked ? (
          <View style={{ gap: space.md }}>
            <Text style={{ color: colors.fg, fontSize: 19, fontWeight: "800" }}>
              {label ? `Streams for ${label.toLowerCase()}` : "Streams"}
            </Text>
            {streams.isFetching ? (
              <Loading label="Finding sources, this can take a minute" />
            ) : streams.error ? (
              <Notice
                title="Couldn't look for streams"
                detail={streams.error.message}
                action="Try again"
                onAction={() => streams.refetch()}
              />
            ) : streams.data?.length ? (
              streams.data.map((stream, index) => (
                <StreamRow key={`${stream.url}-${index}`} stream={stream} title={params.title} />
              ))
            ) : (
              <Notice
                title="No streams found"
                detail={
                  live
                    ? "This match has no working broadcast right now. Try again closer to the start."
                    : "None of the sources has this title at the moment."
                }
                action="Look again"
                onAction={() => streams.refetch()}
              />
            )}
          </View>
        ) : null}
      </View>
    </ScrollView>
  );
}

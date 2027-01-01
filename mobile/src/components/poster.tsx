import { Image } from "expo-image";
import { router } from "expo-router";
import { FlatList, Pressable, Text, View } from "react-native";

import type { Title } from "@/lib/api";
import { colors, radius, space } from "@/theme";

export function openTitle(title: Title) {
  router.push({
    pathname: "/watch",
    params: {
      source: title.source,
      id: title.id,
      title: title.title,
      path: title.path,
      series: title.series ? "1" : "0",
      poster: title.poster,
      backdrop: title.backdrop,
      year: title.year,
      rating: title.rating,
      overview: title.overview,
    },
  });
}

export function Poster({ title, width }: { title: Title; width: number }) {
  return (
    <Pressable
      accessibilityRole="button"
      accessibilityLabel={title.title}
      onPress={() => openTitle(title)}
      style={({ pressed }) => ({ width, gap: 6, opacity: pressed ? 0.7 : 1 })}
    >
      <View
        style={{
          width,
          aspectRatio: 2 / 3,
          borderRadius: radius.md,
          borderCurve: "continuous",
          overflow: "hidden",
          backgroundColor: colors.raised,
        }}
      >
        {title.poster ? (
          <Image source={title.poster} style={{ flex: 1 }} contentFit="cover" transition={150} recyclingKey={title.id} />
        ) : (
          <View style={{ flex: 1, justifyContent: "center", padding: space.sm }}>
            <Text style={{ color: colors.dim, fontSize: 13, textAlign: "center" }} numberOfLines={4}>
              {title.title}
            </Text>
          </View>
        )}
        {title.rating ? (
          <View
            style={{
              position: "absolute",
              top: 6,
              left: 6,
              paddingHorizontal: 6,
              paddingVertical: 2,
              borderRadius: 6,
              backgroundColor: "rgba(13,11,18,0.8)",
            }}
          >
            <Text style={{ color: colors.warn, fontSize: 11, fontWeight: "700", fontVariant: ["tabular-nums"] }}>
              {title.rating}
            </Text>
          </View>
        ) : null}
      </View>
      <Text style={{ color: colors.fg, fontSize: 13, fontWeight: "600" }} numberOfLines={1}>
        {title.title}
      </Text>
    </Pressable>
  );
}

export function Rail({ heading, titles }: { heading: string; titles: Title[] }) {
  return (
    <View style={{ gap: space.md }}>
      <Text style={{ color: colors.fg, fontSize: 19, fontWeight: "800", paddingHorizontal: space.lg }}>{heading}</Text>
      <FlatList
        horizontal
        data={titles}
        keyExtractor={(item, index) => `${item.source}-${item.id}-${index}`}
        renderItem={({ item }) => <Poster title={item} width={124} />}
        showsHorizontalScrollIndicator={false}
        contentContainerStyle={{ paddingHorizontal: space.lg, gap: space.md }}
        initialNumToRender={4}
        windowSize={5}
      />
    </View>
  );
}
